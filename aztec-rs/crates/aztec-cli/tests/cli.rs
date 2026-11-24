//! Runs the `aztec-rs` binary on the first of the committed public transactions' AVM inputs.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture() -> PathBuf {
    let txs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/avm/txs");
    (0..)
        .map(|n| txs.join(n.to_string()).join("avm_inputs.bin"))
        .take(64)
        .find(|p| p.exists())
        .expect("testdata/avm has a public transaction")
}

fn aztec_rs(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_aztec-rs")).args(args).output().expect("cannot run aztec-rs")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aztec-cli-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("cannot create a temporary directory");
    dir
}

#[test]
fn avm_simulate_checks_public_inputs_and_writes_the_result() {
    let dir = temp_dir("simulate");
    let fixture = fixture();
    let out = aztec_rs(&[
        "avm_simulate",
        "--avm-inputs",
        fixture.to_str().unwrap_or(""),
        "--check-public-inputs",
        "-o",
        dir.to_str().unwrap_or(""),
    ]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let result = std::fs::read(dir.join("tx_simulation_result.bin")).expect("no result written");
    let decoded =
        aztec_wire::decode_tx_simulation_result(&result).expect("cannot decode the result");
    assert!(decoded.public_inputs.is_some());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_different_prover_id_fails_the_public_inputs_check() {
    let fixture = fixture();
    let out = aztec_rs(&[
        "avm_simulate",
        "--avm-inputs",
        fixture.to_str().unwrap_or(""),
        "--check-public-inputs",
        "--prover-id",
        "0x1234",
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("proverId"));
}

#[test]
fn missing_input_fails() {
    let out = aztec_rs(&["avm_simulate", "--avm-inputs", "/nonexistent/avm_inputs.bin"]);
    assert!(!out.status.success());
}
