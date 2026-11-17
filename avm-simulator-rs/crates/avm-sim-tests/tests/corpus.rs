//! Level 2 parity: every input of the precomputed corpus gives the public inputs it embeds and the
//! C++ simulator's result.

use std::path::PathBuf;

use avm_sim_tests::{CORPUS_DIR_VAR, check_parity, corpus_inputs};

#[test]
fn corpus_matches_the_cpp_simulator() {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!(
            "{CORPUS_DIR_VAR} is not set: skipping the corpus parity test (see scripts/gen_corpus.sh)"
        );
        return;
    };
    let inputs = corpus_inputs(&PathBuf::from(dir));
    assert!(!inputs.is_empty(), "the corpus has no inputs");
    let mut failures = Vec::new();
    for input in &inputs {
        let name = input.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
        match check_parity(input) {
            Ok(result) => eprintln!(
                "ok   {name}: revert code {:?}, {} instructions",
                result.revert_code, result.instructions_executed
            ),
            Err(differences) => {
                eprintln!("FAIL {name}");
                for d in &differences {
                    eprintln!("       {d}");
                }
                failures.push(name);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} corpus inputs differ: {failures:?}",
        failures.len(),
        inputs.len()
    );
}
