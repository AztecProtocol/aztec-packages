//! Runs the `avm-sim` binary on the committed epoch fixture's first public transaction.

use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture() -> PathBuf {
    let txs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/epoch/txs");
    (0..)
        .map(|n| txs.join(n.to_string()).join("avm_inputs.bin"))
        .take(64)
        .find(|p| p.exists())
        .expect("the epoch fixture has a public transaction")
}

fn avm_sim(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_avm-sim")).args(args).output().expect("cannot run avm-sim")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("avm-sim-cli-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("cannot create a temporary directory");
    dir
}

#[test]
fn avm_simulate_checks_public_inputs_and_writes_the_result() {
    let dir = temp_dir("simulate");
    let fixture = fixture();
    let out = avm_sim(&[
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
        avm_sim_wire::decode_tx_simulation_result(&result).expect("cannot decode the result");
    assert!(decoded.public_inputs.is_some());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_different_prover_id_fails_the_public_inputs_check() {
    let fixture = fixture();
    let out = avm_sim(&[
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
    let out = avm_sim(&["avm_simulate", "--avm-inputs", "/nonexistent/avm_inputs.bin"]);
    assert!(!out.status.success());
}

#[test]
fn guest_input_then_guest_run() {
    let dir = temp_dir("guest");
    let fixture = fixture();
    let input = dir.join("guest_input.bin");
    let output = dir.join("guest_output.bin");
    let out = avm_sim(&[
        "guest-input",
        "--avm-inputs",
        fixture.to_str().unwrap_or(""),
        "-o",
        input.to_str().unwrap_or(""),
    ]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = avm_sim(&[
        "guest-run",
        "--input",
        input.to_str().unwrap_or(""),
        "-o",
        output.to_str().unwrap_or(""),
    ]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let guest = avm_sim_guest::decode_output(&std::fs::read(&output).expect("no output"))
        .expect("cannot decode");
    let expected =
        avm_sim_wire::decode_avm_proving_inputs(&std::fs::read(&fixture).expect("no fixture"))
            .expect("decode");
    assert_eq!(guest.public_inputs, expected.public_inputs);
    std::fs::remove_dir_all(dir).ok();
}
