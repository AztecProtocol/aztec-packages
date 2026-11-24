//! Generates the wsdb and cdb Rust clients with ipc-codegen into `generated/`, which is not
//! checked in. The generator is TypeScript run by node, so a missing node fails the build here
//! with a message that says so.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Service {
    dir: &'static str,
    schema: &'static str,
    prefix: &'static str,
}

const SERVICES: [Service; 2] = [
    Service {
        dir: "wsdb",
        schema: "barretenberg/cpp/src/barretenberg/wsdb_ref/wsdb_schema.jsonc",
        prefix: "wsdb",
    },
    Service {
        dir: "cdb",
        schema: "barretenberg/cpp/src/barretenberg/cdb/cdb_schema.json",
        prefix: "cdb",
    },
];

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../../..").canonicalize().expect("the repository root exists");
    let generator = root.join("ipc-codegen/src/generate.ts");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", root.join("ipc-codegen/src").display());
    println!("cargo:rerun-if-changed={}", root.join("ipc-codegen/templates").display());
    for service in &SERVICES {
        let schema = root.join(service.schema);
        println!("cargo:rerun-if-changed={}", schema.display());
        generate(&generator, &schema, &manifest.join("generated").join(service.dir), service);
    }
}

fn generate(generator: &Path, schema: &Path, out: &Path, service: &Service) {
    fs::create_dir_all(out).expect("creates the generated directory");
    let status = Command::new("node")
        .args(["--experimental-strip-types", "--no-warnings"])
        .arg(generator)
        .arg("--schema")
        .arg(schema)
        .args(["--lang", "rust", "--client", "--uds", "--out"])
        .arg(out)
        .status();
    match status {
        Ok(status) if status.success() => {}
        Ok(status) => panic!(
            "ipc-codegen failed ({status}) generating the {} client from {}",
            service.dir,
            schema.display()
        ),
        Err(e) => panic!(
            "aztec-epoch-sources generates its wsdb and cdb clients with ipc-codegen, which needs \
             node (22 or newer) on the PATH: could not run it ({e})"
        ),
    }
    let module = format!(
        "pub mod backend;\npub mod error;\npub mod {p}_client;\npub mod {p}_types;\n",
        p = service.prefix
    );
    let path = out.join("mod.rs");
    if fs::read_to_string(&path).ok().as_deref() != Some(module.as_str()) {
        fs::write(&path, module).expect("writes the module list");
    }
}
