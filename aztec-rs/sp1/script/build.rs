//! Builds the guest programs in ../program with the guest features matching this build's (`bump`),
//! and copies the ELF of each to `../program/target/<program>-<variant>.elf`, where the variant is
//! `default` or `bump`. The driver reads an ELF by path; this build only keeps the guests current.
//! The guests' own target directory holds one ELF per program, which all variants share, so each
//! variant's ELF is copied to a name of its own.

use std::path::PathBuf;

const PROGRAM_DIR: &str = "../program";

fn main() {
    let features: Vec<String> = [("CARGO_FEATURE_BUMP", "bump")]
        .into_iter()
        .filter(|(var, _)| std::env::var_os(var).is_some())
        .map(|(_, feature)| feature.to_string())
        .collect();
    let variant = if features.is_empty() { "default" } else { "bump" };
    let args = sp1_build::BuildArgs { features, locked: true, ..Default::default() };
    sp1_build::build_program_with_args(PROGRAM_DIR, args.clone());

    let metadata = cargo_metadata::MetadataCommand::new()
        .manifest_path(format!("{PROGRAM_DIR}/Cargo.toml"))
        .exec()
        .expect("cargo metadata of the guest");
    let elfs = sp1_build::generate_elf_paths(&metadata, Some(&args)).expect("guest ELF paths");
    let out_dir = PathBuf::from(PROGRAM_DIR).join("target");
    for (binary, elf) in elfs {
        let copy = out_dir.join(format!("{binary}-{variant}.elf"));
        std::fs::copy(&elf, &copy).expect("copy the guest ELF");
        println!("cargo:rerun-if-changed={}", copy.display());
    }
}
