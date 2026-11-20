use avm_sim_core::instruction::decode;
use avm_sim_tests::{load_inputs, public_tx_fixtures};

/// Every instruction of the bytecode the epoch fixture's public transactions call decodes, and the
/// instructions tile the bytecode.
#[test]
fn fixture_bytecode_decodes() {
    let classes = public_tx_fixtures()
        .iter()
        .flat_map(|path| load_inputs(path).hints.contract_classes)
        .collect::<Vec<_>>();
    assert!(!classes.is_empty());
    for hint in &classes {
        let code = &hint.class.packed_bytecode;
        let mut pc = 0u32;
        let mut count = 0;
        while (pc as usize) < code.len() {
            let instruction = decode(code, pc).unwrap_or_else(|e| panic!("pc {pc}: {e:?}"));
            pc += instruction.size();
            count += 1;
        }
        assert_eq!(pc as usize, code.len());
        assert!(count > 0);
    }
}
