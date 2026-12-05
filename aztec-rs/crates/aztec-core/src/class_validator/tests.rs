//! Unit-level checks of the encoding v2 validator: UNIT_A and UNIT_B (leanVM-bake r4-merkle-t253
//! df5d5a506e `docs/vm-rev4/encode_ref.py`), the opset bytes and `abiv`, R1's lengths and the
//! discrete logarithm. The differential against `validate_ref.py` (its refusals, `cases()`,
//! `cv4_tamper.py`'s edits and 8,000 random mutations) is `tests/class_v2_corpus.rs`.

use alloc::string::String;
use alloc::vec::Vec;

use super::*;

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| alloc::format!("{x:02x}")).collect()
}

/// UNIT_A (`encode_ref.UNIT_A`), as `encode_ref.py` prints it.
const UNIT_A: [&str; 14] = [
    "0200020000000000000000000000000007000000000000000000000000000000",
    "0100020203000000000000000000000000000000000000000000000000000000",
    "0301040005000000000000000000000004000000000000000000000000000000",
    "06000a0c0d0e0f10120000000000000000000000000000000000000000000000",
    "07011416181a1c00000000000000000000000000000000000000000000000000",
    "1c011e2022240000000000000000000000000000000000000000000000000000",
    "1e00012800000000000000000000000000000000000000000000000000000000",
    "1e00052a2c2e0000000000000000000000000000000000000000000000000000",
    "1e03092c2e2f0000000000000000000000000000000000000000000000000000",
    "0b00323334350000000000000000000000000000000000000000000000000000",
    "05053c3d3e3f4044454900000000000000000000000000000000000000000000",
    "0d00505152000000000000000000000000000000000000000000000000000000",
    "1b00525300000000000000000000000000000000000000000000000000000000",
    "1d00222400000000000000000000000000000000000000000000000000000000",
];

fn unit_a() -> Vec<u8> {
    UNIT_A.iter().flat_map(|h| bytes(h)).collect()
}

/// `encode_ref._unit_b(n)`: XORs, a SET every 5th, ending in a plain JUMP (its marker mode 1).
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
    out.extend_from_slice(&encode_instr(op::JUMP, 1, &[3, 0, 1]).unwrap());
    out
}

fn rule_of(code: &[u8]) -> Option<Rule> {
    validate_unit(code).err().map(|r| r.rule)
}

#[test]
fn unit_a_encodes_as_the_reference_does() {
    let a: [(u8, u8, &[u64]); 14] = [
        (op::SET, 0, &[2, 7, 0]),
        (op::MUL, 0, &[2, 2, 3]),
        (op::DEREF, 1, &[4, 2, 5]),
        (op::BLAKE3, 0, &[10, 12, 13, 14, 15, 16, 18]),
        (op::MULMOD, 1, &[20, 22, 24, 26, 28]),
        (op::CALL, 1, &[30, 32, 34, 36]),
        (op::EFF, 0, &[1, 40]),
        (op::EFF, 0, &[5, 42, 44, 46]),
        (op::EFF, 3, &[9, 44, 46, 47]),
        (op::ALU_ADDC, 0, &[50, 51, 52, 53]),
        (op::KECCAK, 5, &[60, 61, 62, 63, 64, 68, 69, 73]),
        (op::ALU_ROTR, 0, &[80, 81, 82]),
        (op::ALU_SHR10, 0, &[82, 83]),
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
    assert_eq!(validate_unit(&unit_a()).unwrap().len(), 14);
    assert_eq!(validate_unit(&unit_b(100)).unwrap().len(), 100);
    // R9 is opcode-only: a unit ending in a conditional-looking JUMP passes; so does MUL's range flag.
    let jump = encode_instr(op::JUMP, 1, &[3, 0, 1]).unwrap();
    for first in [encode_instr(op::SET, 0, &[2, 0, 0]), encode_instr(op::MUL, 1, &[2, 3, 4])] {
        let code = [first.unwrap(), jump].concat();
        assert!(validate_unit(&code).is_ok());
    }
    // r4-pub's PHASE (kind 18) and ENQUEUE_PUBLIC's teardown bit.
    let phase = encode_instr(op::EFF, 0, &[u64::from(eff::PHASE), 126]).unwrap();
    let enqueue = encode_instr(op::EFF, 7, &[u64::from(eff::ENQUEUE_PUBLIC), 2, 4, 6]).unwrap();
    assert!(validate_unit(&[phase, enqueue, jump].concat()).is_ok());
}

#[test]
fn each_rule_refuses_and_r7_is_withdrawn() {
    let a = unit_a();
    let with = |pc: usize, at: usize, v: u8| {
        let mut x = a.clone();
        x[32 * pc + at] = v;
        rule_of(&x)
    };
    assert_eq!(with(1, 0, op::SHA256), Some(Rule::R2));
    assert_eq!(with(1, 0, op::DOT), Some(Rule::R2));
    assert_eq!(with(1, 0, 31), Some(Rule::R2));
    for kind in [eff::SLH_VERIFY, eff::EC_DSM, 16, 17, 19, 255] {
        assert_eq!(with(6, 2, kind), Some(Rule::R3), "kind {kind}");
    }
    assert_eq!(with(8, 1, 8), Some(Rule::R4)); // ENQUEUE_PUBLIC mode bit 3
    assert_eq!(with(13, 3, 127), Some(Rule::R5)); // END returns_hash at 127
    assert_eq!(with(8, 4, 127), Some(Rule::R5)); // Q31: an EFF 1-cell operand counts 2 cells
    // The old R7 (EMIT_LOG I0 = g^17) is R8 now.
    let mut x = a.clone();
    x[32 * 7 + 16..32 * 7 + 24].copy_from_slice(&g_pow(17).to_le_bytes());
    assert_eq!(rule_of(&x), Some(Rule::R8));
    let mut x = a.clone();
    x[32 * 2 + 16..32 * 2 + 24].copy_from_slice(&g_pow(1 << 16).to_le_bytes());
    assert_eq!(rule_of(&x), Some(Rule::R6));
    assert_eq!(with(1, 14, 1), Some(Rule::R8));
    assert_eq!(rule_of(&a[..32 * 13]), Some(Rule::R9));
}

#[test]
fn the_opset_bytes_are_the_references() {
    assert_eq!(
        hex(&opset_bytes()),
        "00030100010101010403000101010602030100010203030507000104010607040602000101010c0c060607010008010101010108070603000808080808061c05030008010808061d0201000808050cfff0010101010a010a0b06070d0e0a0301000101010b040100010101010c0301000101010d0301000101010e0301000101010f0301000101011002010001011102010001011202010001011302010001011402010001011502010001011602010001011702010001011802010001011902010001011a02010001011b02010001011e000101081e010101081e02020108081e030101081e040101081e0503010808081e06020108081e070101081e08020101081e0906ff08010806070d1e0a020108081e0b00011e0c00011e0d0101011e120101080f"
    );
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

#[cfg(feature = "pq1fr")]
mod bound {
    use super::*;
    use crate::Fr;

    #[test]
    fn the_keys_are_derived() {
        assert_eq!(*blake3::hash(b"aztec-pq/fr1/CODE").as_bytes(), CODE_KEY);
        assert_eq!(*blake3::hash(b"aztec-pq/fr1/FNLEAF").as_bytes(), K_FNLEAF);
    }

    /// This validator's `abiv` is the protocol's (encoding v2, E-interface.md §3i (1),
    /// `abiv_vectors.json`), and the spec's span examples.
    #[test]
    fn abiv_and_spans_are_the_references() {
        assert_eq!(abiv(), FNLEAF_ABIV);
        assert_eq!(
            hex(&FNLEAF_ABIV),
            "0fe0a66cb74044e3b6f615a6645fa599e4ac9d8bade833975703b609f6bab649"
        );
        assert_eq!(unit_span(32), 0x1_0000_0000);
        assert_eq!(unit_span(1024), 0x1_0000_0000);
        assert_eq!(unit_span(1056), 0x1b);
        assert_eq!(unit_span(4096), 0x145);
        assert_eq!(unit_span(0), 1);
    }

    #[test]
    fn selectors_are_u32() {
        assert_eq!(selector_u32(&Fr::from_u64(0xffff_ffff)), Some(u32::MAX));
        assert_eq!(selector_u32(&Fr::from_u64(1 << 32)), None);
        let f = PrivateFunction { selector: Fr::from_u64(1 << 32), code: unit_a() };
        assert_eq!(functions_root(core::slice::from_ref(&f)), None);
        assert_eq!(validate_functions(&[f]), Err(ClassRefusal::SelectorRange));
    }

    #[test]
    fn a_class_is_refused_at_its_first_bad_unit() {
        let f =
            |selector, code: Vec<u8>| PrivateFunction { selector: Fr::from_u64(selector), code };
        let good = alloc::vec![f(2, unit_a()), f(1, unit_b(100))];
        let root = validated_functions_root(&good).unwrap();
        let expected = crate::hashing::compute_private_functions_root(&[
            (Fr::from_u64(1), program_id(1, &unit_b(100))),
            (Fr::from_u64(2), program_id(2, &unit_a())),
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
