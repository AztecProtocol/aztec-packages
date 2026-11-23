//! What the input builders (`input-builders/<program>-input-builder`) share. An input builder turns
//! the raw inputs of one guest program (proofs, verification keys, transactions) into the guest's
//! input, a list of byte frames that the guest reads in order, and writes it as a ZisK input file.
//! The file is all a prover needs of the program's input: nothing after the builder knows which
//! program it is for.
//!
//! The same file is the input of the program's guest in SP1 where it has one (`avm`, `chonk`,
//! `honk`, `honk-epoch` and `ipa`): the SP1 driver passes each frame to the guest as one
//! `SP1Stdin::write_vec`.
//!
//! A builder may also compute the public output the guest must commit, by running the program
//! natively on the same input (`--expected-output`); the driver compares it with the guest's.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Args;

/// The options every input builder takes: where to write the input and the expected output.
#[derive(Args)]
pub struct OutputArgs {
    /// Where to write the guest's input, a ZisK input file.
    #[arg(short = 'o', long = "output")]
    pub output: PathBuf,
    /// Also runs the program natively on the input and writes the public output it commits (the
    /// bytes the guest must commit, without the zero padding of ZisK's 256 bytes), for the
    /// driver's `--expected-output`. Fails, after writing the input, if the native run rejects it.
    #[arg(long = "expected-output")]
    pub expected_output: Option<PathBuf>,
}

impl OutputArgs {
    /// Writes the input made of `frames`, and with `--expected-output` the public output that
    /// `expected` computes by running the program natively on them; prints what it wrote.
    pub fn write(
        &self,
        name: &str,
        frames: &[&[u8]],
        expected: impl FnOnce() -> Result<Vec<u8>>,
    ) -> Result<()> {
        write_input(&self.output, frames)?;
        println!(
            "input: {name}: {} frames, {} bytes in {}",
            frames.len(),
            std::fs::metadata(&self.output).map_or(0, |m| m.len()),
            self.output.display()
        );
        if let Some(path) = &self.expected_output {
            let output = expected().context("the native program rejects the input")?;
            std::fs::write(path, &output)
                .with_context(|| format!("cannot write {}", path.display()))?;
            println!("expected output: {} bytes in {}", output.len(), path.display());
        }
        Ok(())
    }
}

/// Writes a ZisK input file of `frames`, which the guest reads in order: each is its length as 8
/// little-endian bytes, then its bytes, padded with zeros to a multiple of 8. ZisK maps the file
/// after one word of its own, so the guest reads each frame at an address aligned for words.
pub fn write_input(path: &Path, frames: &[&[u8]]) -> Result<()> {
    let mut file = Vec::new();
    for frame in frames {
        file.extend_from_slice(&(frame.len() as u64).to_le_bytes());
        file.extend_from_slice(frame);
        file.resize(file.len().next_multiple_of(8), 0);
    }
    std::fs::write(path, file).with_context(|| format!("cannot write {}", path.display()))
}

/// Reads the file `path`.
pub fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// The frames of a list of proof directories, as the verifier programs read them: the number of
/// directories as 8 little-endian bytes, then the `files` of each directory, in order.
pub fn counted_files(dirs: &[PathBuf], files: &[&str]) -> Result<Vec<Vec<u8>>> {
    let mut frames = vec![(dirs.len() as u64).to_le_bytes().to_vec()];
    for dir in dirs {
        for file in files {
            frames.push(read(&dir.join(file))?);
        }
    }
    Ok(frames)
}

/// The directories as one name, for what a builder prints.
pub fn names(dirs: &[PathBuf]) -> String {
    dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(" ")
}

/// Runs a builder's `main` body, reporting an error as the tools do.
pub fn run(main: impl FnOnce() -> Result<()>) -> ExitCode {
    match main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_length_prefixed_and_padded_to_words() {
        let path = std::env::temp_dir().join("input-builder-common-frames-test.bin");
        write_input(&path, &[&[1, 2, 3], &[], &[9; 8]]).unwrap();
        let file = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut expected = 3u64.to_le_bytes().to_vec();
        expected.extend([1, 2, 3, 0, 0, 0, 0, 0]);
        expected.extend(0u64.to_le_bytes());
        expected.extend(8u64.to_le_bytes());
        expected.extend([9; 8]);
        assert_eq!(file, expected);
    }
}
