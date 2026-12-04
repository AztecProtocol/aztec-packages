//! With the `compiled-in` feature, tells the crate where the two client programs' bytecodes are
//! (`AZTEC_LEANVM_BYTECODE_DIR`, by default `bytecode/` in this crate), and fails the build if they
//! are missing. They are not committed: `aztec_turbo/README.md` in leanvm-bake says where they come
//! from.

use std::path::PathBuf;

fn main() {
    println!("cargo::rerun-if-env-changed=AZTEC_LEANVM_BYTECODE_DIR");
    if std::env::var_os("CARGO_FEATURE_COMPILED_IN").is_none() {
        return;
    }
    let dir = match std::env::var_os("AZTEC_LEANVM_BYTECODE_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"))
            .join("bytecode"),
    };
    for name in ["private.bin", "public.bin"] {
        let file = dir.join(name);
        println!("cargo::rerun-if-changed={}", file.display());
        assert!(
            file.is_file(),
            "the leanVM client bytecode {} is missing: copy the fixture's bytecode/ there, or set \
             AZTEC_LEANVM_BYTECODE_DIR",
            file.display()
        );
    }
    println!("cargo::rustc-env=AZTEC_LEANVM_BYTECODE_DIR={}", dir.display());
}
