//! Generates the epoch builder service's Rust server and client with ipc-codegen into
//! `generated/`, which is not checked in. The generator is TypeScript run by node, so a missing
//! node fails the build here with a message that says so.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SCHEMA: &str = "aztec-rs/input-builders/aztec-epoch-builder/epoch_builder_schema.jsonc";

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../../..").canonicalize().expect("the repository root exists");
    let generator = root.join("ipc-codegen/src/generate.ts");
    let schema = root.join(SCHEMA);
    let out = manifest.join("generated/api");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", root.join("ipc-codegen/src").display());
    println!("cargo:rerun-if-changed={}", root.join("ipc-codegen/templates").display());
    println!("cargo:rerun-if-changed={}", schema.display());
    fs::create_dir_all(&out).expect("creates the generated directory");
    let status = Command::new("node")
        .args(["--experimental-strip-types", "--no-warnings"])
        .arg(&generator)
        .arg("--schema")
        .arg(&schema)
        .args(["--lang", "rust", "--client", "--server", "--uds", "--out"])
        .arg(&out)
        .status();
    match status {
        Ok(status) if status.success() => {}
        Ok(status) => panic!("ipc-codegen failed ({status}) generating from {}", schema.display()),
        Err(e) => panic!(
            "aztec-epoch-service generates its server and client with ipc-codegen, which needs \
             node (22 or newer) on the PATH: could not run it ({e})"
        ),
    }
    let module = "pub mod backend;\npub mod epoch_builder_client;\npub mod epoch_builder_server;\n\
                  pub mod epoch_builder_types;\npub mod error;\n";
    let path = out.join("mod.rs");
    if fs::read_to_string(&path).ok().as_deref() != Some(module) {
        fs::write(&path, module).expect("writes the module list");
    }
}
