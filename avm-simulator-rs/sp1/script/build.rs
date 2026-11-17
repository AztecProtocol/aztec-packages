//! Builds the guest in ../program with the guest features matching this build's (`bump`,
//! `full-output`), and copies its ELF to OUT_DIR for `src/main.rs` to embed. Cargo keeps one
//! OUT_DIR per feature set, while the `SP1_ELF_*` path that `include_elf!` uses is in the guest's
//! target directory, which all variants share: a build of one variant could otherwise embed
//! another's ELF.

use std::path::PathBuf;

const PROGRAM_DIR: &str = "../program";

fn main() {
    let features: Vec<String> =
        [("CARGO_FEATURE_BUMP", "bump"), ("CARGO_FEATURE_FULL_OUTPUT", "full-output")]
            .into_iter()
            .filter(|(var, _)| std::env::var_os(var).is_some())
            .map(|(_, feature)| feature.to_string())
            .collect();
    let args = sp1_build::BuildArgs { features, locked: true, ..Default::default() };
    sp1_build::build_program_with_args(PROGRAM_DIR, args.clone());

    let metadata = cargo_metadata::MetadataCommand::new()
        .manifest_path(format!("{PROGRAM_DIR}/Cargo.toml"))
        .exec()
        .expect("cargo metadata of the guest");
    let elfs = sp1_build::generate_elf_paths(&metadata, Some(&args)).expect("guest ELF paths");
    let [(_, elf)] = elfs.as_slice() else {
        panic!("expected one guest binary, found {elfs:?}");
    };
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let embedded = out_dir.join("avm-sim-sp1-program.elf");
    std::fs::copy(elf, &embedded).expect("copy the guest ELF");
    println!("cargo:rustc-env=AVM_SIM_SP1_ELF={}", embedded.display());
}
