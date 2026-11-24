//! Runs the `aztec-rs` binary.

use std::process::Command;

fn aztec_rs(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_aztec-rs")).args(args).output().expect("cannot run aztec-rs")
}

#[test]
fn missing_input_fails() {
    let out = aztec_rs(&["avm_simulate", "--avm-inputs", "/nonexistent/avm_inputs.bin"]);
    assert!(!out.status.success());
}
