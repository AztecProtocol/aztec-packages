//! R1-R9 against leanVM-bake's references: `cv4_tamper.py`'s malicious-prover cases and
//! `validate_ref.selfcheck`'s refusals, each refused at its rule (generated from
//! `aztec_rollup/{cv4_tamper,validate_ref}.py` at leanVM-bake d92ae80), a differential over single
//! byte and K word changes of UNIT_A (`mutations.txt`, the rule `validate_ref` gives each), and the
//! honest units.

use alloc::string::String;
use alloc::vec::Vec;

use super::*;

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| alloc::format!("{x:02x}")).collect()
}

fn unit_a() -> Vec<u8> {
    UNIT_A.iter().flat_map(|h| bytes(h)).collect()
}

/// `encode_ref._unit_b(n)`: XORs, a SET every 5th, ending in a plain JUMP.
fn unit_b(n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..n - 1 {
        let instr = if i % 5 == 0 {
            encode_instr(op::SET, 0, &[i % 100, i.wrapping_mul(0x9E37_79B9_7F4A_7C15), 0])
        } else {
            encode_instr(op::XOR, 0, &[i % 120, (i + 1) % 120, (i + 2) % 120])
        };
        out.extend_from_slice(&instr.unwrap());
    }
    out.extend_from_slice(&encode_instr(op::JUMP, 0, &[3, 0, 1]).unwrap());
    out
}

fn rule_of(code: &[u8]) -> Option<Rule> {
    validate_unit(code).err().map(|r| r.rule)
}

include!("cases.rs");

#[test]
fn unit_a_encodes_as_the_reference_does() {
    let a: [(u8, u8, &[u64]); 13] = [
        (op::SET, 0, &[2, 7, 0]),
        (op::MUL, 0, &[2, 2, 3]),
        (op::DEREF, 1, &[4, 2, 5]),
        (op::BLAKE3, 0, &[10, 12, 13, 14, 15, 16, 18]),
        (op::MULMOD, 1, &[20, 22, 24, 26, 28]),
        (op::CALL, 1, &[30, 32, 34, 36]),
        (op::EFF, 0, &[1, 40]),
        (op::EFF, 0, &[5, 3, 42, 43]),
        (op::EFF, 3, &[9, 44, 46, 47]),
        (op::SHA256, 0, &[50, 52, 53, 54, 55, 56]),
        (op::KECCAK, 5, &[60, 61, 62, 63, 64, 68, 69, 73]),
        (op::EFF, 1, &[15, 80, 81]),
        (op::END, 0, &[34, 36]),
    ];
    let decoded = validate_unit(&unit_a()).unwrap();
    for (i, (opcode, mode, operands)) in a.iter().enumerate() {
        assert_eq!(hex(&encode_instr(*opcode, *mode, operands).unwrap()), UNIT_A[i], "pc {i}");
        assert_eq!((decoded[i].opcode, decoded[i].mode), (*opcode, *mode), "pc {i}");
        assert_eq!(decoded[i].operands(), *operands, "pc {i}");
    }
}

#[test]
fn the_honest_units_pass() {
    assert_eq!(validate_unit(&unit_a()).unwrap().len(), 13);
    assert_eq!(validate_unit(&unit_b(100)).unwrap().len(), 100);
    // R9 is opcode-only: a unit ending in a conditional-looking JUMP passes.
    let mut code = encode_instr(op::SET, 0, &[2, 0, 0]).unwrap().to_vec();
    code.extend_from_slice(&encode_instr(op::JUMP, 0, &[3, 0, 1]).unwrap());
    assert!(validate_unit(&code).is_ok());
}

#[test]
fn every_cv4_tamper_case_is_refused_at_its_rule() {
    let a = unit_a();
    let mut refused = 0;
    for (name, pc, instr, rule) in CV4_CASES {
        let mut code = a.clone();
        code[32 * pc..32 * pc + 32].copy_from_slice(&bytes(instr));
        assert_eq!(rule_of(&code), rule, "{name}");
        refused += usize::from(rule.is_some());
    }
    assert_eq!(refused, 54);
}

#[test]
fn every_validate_ref_refusal_is_refused_at_its_rule() {
    for (i, (code, rule)) in VALIDATE_REF_CASES.iter().enumerate() {
        assert_eq!(rule_of(&bytes(code)), Some(*rule), "case {i}");
    }
}

#[test]
fn every_rule_has_a_refusal() {
    let mut seen = [false; 9];
    let rules = VALIDATE_REF_CASES.iter().map(|(_, r)| *r);
    for rule in rules.chain(CV4_CASES.iter().filter_map(|c| c.3)) {
        seen[rule as usize] = true;
    }
    assert!(seen.iter().all(|s| *s));
}

#[test]
fn single_byte_and_word_changes_are_refused_as_the_reference_refuses_them() {
    let a = unit_a();
    let mut count = 0;
    for line in include_str!("mutations.txt").lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let pc: usize = f[1].parse().unwrap();
        let mut code = a.clone();
        match f[0] {
            "b" => code[32 * pc + f[2].parse::<usize>().unwrap()] = f[3].parse().unwrap(),
            _ => {
                let at = 32 * pc + f[2].parse::<usize>().unwrap();
                let w = u64::from_str_radix(f[3], 16).unwrap();
                code[at..at + 8].copy_from_slice(&w.to_le_bytes());
            }
        }
        let expected = match f[4] {
            "ok" => None,
            "R1" => Some(Rule::R1),
            "R2" => Some(Rule::R2),
            "R3" => Some(Rule::R3),
            "R4" => Some(Rule::R4),
            "R5" => Some(Rule::R5),
            "R6" => Some(Rule::R6),
            "R7" => Some(Rule::R7),
            "R8" => Some(Rule::R8),
            "R9" => Some(Rule::R9),
            r => panic!("rule {r}"),
        };
        assert_eq!(rule_of(&code), expected, "{line}");
        count += 1;
    }
    assert_eq!(count, 11295);
}

#[test]
fn r1_lengths() {
    assert_eq!(rule_of(&[]), Some(Rule::R1));
    assert_eq!(rule_of(&unit_a()[..31]), Some(Rule::R1));
    let mut long = unit_a();
    long.extend_from_slice(&[0; 16]);
    assert_eq!(rule_of(&long), Some(Rule::R1));
    // One instruction past the most: refused before any instruction is decoded.
    assert_eq!(rule_of(&alloc::vec![0u8; MAX_UNIT_BYTES + 32]), Some(Rule::R1));
}

#[test]
fn the_discrete_logarithm_is_exact_below_2_16() {
    let dlog = Dlog::new();
    for e in [0u64, 1, 2, 63, 64, 65, 255, 256, 257, 1000, 40_000, 65_534, 65_535] {
        assert_eq!(dlog.log(g_pow(e)), Some(e as u32), "{e}");
    }
    assert_eq!(dlog.log(g_pow(65_536)), None);
    assert_eq!(dlog.log(g_pow(1 << 40)), None);
    assert_eq!(dlog.log(3), None);
    assert_eq!(dlog.log(0), None);
    assert_eq!(g_pow(64), 0x1b);
}

#[test]
fn the_opset_bytes_are_the_references() {
    assert_eq!(
        hex(&opset_bytes()),
        "0003010001010101030100010101020301000102030305070001040106070403010001010106070100080101010101080706030008080808080610050300080108080611020100080809060100080101010108050cfff0010101010a010a0b06070d0e12000101081201010108120202010808120301010812040101081205030109010112060201080812070101081208020101081209050f0801080607120a02010808120b0001120c0001120d010101120e02010808120f050701010c060710"
    );
}

#[cfg(feature = "pq1fr")]
mod bound {
    use super::*;
    use crate::Fr;

    #[test]
    fn the_keys_are_derived() {
        assert_eq!(blake3::derive_key("aztec-pq/v1/CODE", b""), CODE_KEY);
        assert_eq!(*blake3::hash(b"aztec-pq/v1/VALIDATED_FN").as_bytes(), K_VALFN);
    }

    #[test]
    fn abiv_code_digests_and_program_ids_are_the_references() {
        let abiv = abiv();
        assert_eq!(hex(&abiv), "35823278c150594b7faa4d4e4a0acd3ef47b187b91aa53068246fd9c0f1a1927");
        let (a, b) = (unit_a(), unit_b(100));
        assert_eq!(
            hex(&code_digest(&a)),
            "da969a6ba9a73130daf40dcdf2c254ec494f638f796fa0dc8f55b04118ff6f27"
        );
        assert_eq!(
            hex(&code_digest(&b)),
            "46acfe898c31065812e3d07486f7549ddf75ccc19df667092683c6e8de08dcce"
        );
        assert_eq!(
            hex(&valfn(&abiv, &code_digest(&a))),
            "f5f4f5f9701ec6c49ab09828134cc1808d63b97a3a887b2a8da256de1666a896"
        );
        assert_eq!(
            hex(&valfn(&abiv, &code_digest(&b))),
            "7071a427953c74ce6decb98fabdf9eed0e4f2d815a9d093cb1745a98eced159e"
        );
        let id = |limbs| Fr::from_canonical_limbs_const(limbs);
        assert_eq!(
            program_id(&abiv, &a),
            id([0xc4c61e70f9f5f4f5, 0x80c14c132898b09a, 0x2a7b883a7ab9638d, 0x16a86616de56a28d])
        );
        assert_eq!(
            program_id(&abiv, &b),
            id([0xce743c9527a47170, 0xed9edfab8fb9ec6d, 0x3c099d5a812d4f0e, 0x1e15edec985a74b1])
        );
    }

    #[test]
    fn a_class_is_refused_at_its_first_bad_unit() {
        let f =
            |selector, code: Vec<u8>| PrivateFunction { selector: Fr::from_u64(selector), code };
        let good = alloc::vec![f(2, unit_a()), f(1, unit_b(100))];
        let root = validated_functions_root(&good).unwrap();
        let abiv = abiv();
        let expected = crate::hashing::compute_private_functions_root(&[
            (Fr::from_u64(1), program_id(&abiv, &unit_b(100))),
            (Fr::from_u64(2), program_id(&abiv, &unit_a())),
        ]);
        assert_eq!(root, expected);

        let mut bad_code = unit_a();
        bad_code[32 + 14] = 1; // MUL's reserved byte 14
        let bad = alloc::vec![f(2, unit_a()), f(1, bad_code)];
        assert!(matches!(
            validated_functions_root(&bad),
            Err(ClassRefusal::Unit(1, Refused { rule: Rule::R8, pc: 1, .. }))
        ));
        let dup = alloc::vec![f(1, unit_a()), f(1, unit_b(10))];
        assert_eq!(validated_functions_root(&dup), Err(ClassRefusal::DuplicateSelector));
        let many: Vec<_> = (0..129).map(|i| f(i, unit_b(2))).collect();
        assert_eq!(validated_functions_root(&many), Err(ClassRefusal::TooManyFunctions));
    }
}
