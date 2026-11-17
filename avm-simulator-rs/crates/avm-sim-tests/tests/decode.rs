use avm_sim_core::instruction::decode;
use avm_sim_tests::{load_inputs, minimal_tx_fixture};

/// Every instruction of the fixture's bytecode decodes, and the instructions tile the bytecode.
#[test]
fn fixture_bytecode_decodes() {
    let inputs = load_inputs(&minimal_tx_fixture());
    for hint in &inputs.hints.contract_classes {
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
