//! Checks that `srs/` holds the SRS data this crate compiles in, as `scripts/gen_ipa_srs.sh` writes
//! it, and tells the crate where it is (`AVM_SIM_IPA_SRS_DIR`). The data is not committed: a
//! build without it, or with data of another format, fails and says what to run.

use std::path::PathBuf;

/// The manifest `avm-sim-ipa-srs` writes for the data this crate reads.
const MANIFEST: &str = "avm-sim-ipa-srs format 2\n\
                        source sha256 72b8cdad9da82b666987e5fe6f5a0804e3a9b5ba750aa5d451b514442fe157b2\n\
                        points 32768\n\
                        window 16\n\
                        table windows 16\n";

fn main() {
    let manifest_dir =
        std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let dir = PathBuf::from(manifest_dir).join("srs");
    let manifest = dir.join("manifest");
    println!("cargo::rerun-if-changed={}", manifest.display());
    match std::fs::read_to_string(&manifest) {
        Ok(found) if found == MANIFEST => {}
        Ok(_) => panic!(
            "the IPA's SRS data in {} is of another format: run avm-simulator-rs/scripts/gen_ipa_srs.sh",
            dir.display()
        ),
        Err(_) => panic!(
            "the IPA's SRS data is missing from {}: run avm-simulator-rs/scripts/gen_ipa_srs.sh, \
             which needs bb's Grumpkin SRS (barretenberg/crs/bootstrap.sh downloads it)",
            dir.display()
        ),
    }
    println!("cargo::rustc-env=AVM_SIM_IPA_SRS_DIR={}", dir.display());
}
