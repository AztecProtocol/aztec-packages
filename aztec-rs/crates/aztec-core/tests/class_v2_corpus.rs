//! R1-R9 (encoding v2) against leanVM-bake r4-merkle-t253 df5d5a506e `docs/vm-rev4/validate_ref.py`:
//! `tests/data/class_v2_corpus.json`, made by `tests/data/class_v2_corpus.py` (`python3 -I`) from
//! that reference, holds units and the verdict `validate_ref.validate_unit` gives each ('ok' or the
//! refused rule). Every verdict here must be the reference's:
//!
//! - `refusals`: `validate_ref.refusal_cases()`, each refused at its rule;
//! - `selfcheck`: `validate_ref.cases()` (the accepted units, the refusals, every single-byte change
//!   of UNIT_A to 1 and 0x80);
//! - `tamper`: `aztec_rollup/cv4_tamper.py`'s byte edits (encoding v1's malicious-prover cases,
//!   the only negative generator at that commit) on the v2 UNIT_A;
//! - `random`: 8,000 seeded random mutations of UNIT_A, UNIT_B and random v2 instructions.

use aztec_core::class_validator::{
    ENC_VERSION, Rule, VALIDATOR_VERSION, encode_instr, op, opset_bytes, validate_unit,
};
use serde_json::Value;

fn corpus() -> Value {
    serde_json::from_str(include_str!("data/class_v2_corpus.json")).expect("parses")
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn rule_name(rule: Rule) -> &'static str {
    match rule {
        Rule::R1 => "R1",
        Rule::R2 => "R2",
        Rule::R3 => "R3",
        Rule::R4 => "R4",
        Rule::R5 => "R5",
        Rule::R6 => "R6",
        Rule::R7 => "R7",
        Rule::R8 => "R8",
        Rule::R9 => "R9",
    }
}

fn verdict(code: &[u8]) -> &'static str {
    match validate_unit(code) {
        Ok(_) => "ok",
        Err(r) => rule_name(r.rule),
    }
}

/// The unit an entry names: `hex`, or a base unit with `diff`.
fn unit(c: &Value, e: &Value) -> Vec<u8> {
    if let Some(h) = e["hex"].as_str() {
        return bytes(h);
    }
    let base = match e["base"].as_str().expect("a base") {
        "A" => "unit_a",
        "B" => "unit_b",
        b => panic!("base {b}"),
    };
    let mut code = bytes(c[base].as_str().expect("a unit"));
    for d in e["diff"].as_array().expect("a diff") {
        let at = d[0].as_u64().expect("an offset") as usize;
        code[at] = u8::try_from(d[1].as_u64().expect("a byte")).expect("a byte");
    }
    code
}

/// Every entry of `section` gets the reference's verdict; returns the tally per verdict.
fn check(section: &str) -> std::collections::BTreeMap<&'static str, usize> {
    let c = corpus();
    let mut tally = std::collections::BTreeMap::new();
    for (i, e) in c[section].as_array().expect("a section").iter().enumerate() {
        let code = unit(&c, e);
        let got = verdict(&code);
        assert_eq!(got, e["verdict"].as_str().expect("a verdict"), "{section} {i}: {}", hex(&code));
        *tally.entry(got).or_insert(0) += 1;
    }
    let want: std::collections::BTreeMap<&str, usize> = c["tally"][section]
        .as_object()
        .expect("a tally")
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_u64().expect("a count") as usize))
        .collect();
    assert_eq!(tally.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(), {
        let mut w: Vec<_> = want.into_iter().collect();
        w.sort();
        w
    });
    tally
}

#[test]
fn the_corpus_is_the_references() {
    let c = corpus();
    assert_eq!(c["enc_version"], ENC_VERSION);
    assert_eq!(c["validator_version"], VALIDATOR_VERSION);
    assert_eq!(c["opset_bytes"].as_str().expect("hex"), hex(&opset_bytes()));
}

#[test]
fn every_validate_ref_refusal_is_refused_at_its_rule() {
    let tally = check("refusals");
    assert!(!tally.contains_key("ok"));
    // Every rule but the withdrawn R7 has a refusal.
    for rule in ["R1", "R2", "R3", "R4", "R5", "R6", "R8", "R9"] {
        assert!(tally.contains_key(rule), "{rule}");
    }
    assert_eq!(tally.values().sum::<usize>(), 52);
}

#[test]
fn every_validate_ref_selfcheck_case_gets_its_verdict() {
    let tally = check("selfcheck");
    assert_eq!(tally.values().sum::<usize>(), 4 + 52 + 891);
}

#[test]
fn every_cv4_tamper_edit_gets_the_references_verdict() {
    let tally = check("tamper");
    assert_eq!(tally.values().sum::<usize>(), 58);
    assert_eq!(tally.get("ok"), Some(&11));
}

#[test]
fn random_mutations_get_the_references_verdicts() {
    let tally = check("random");
    assert_eq!(tally.values().sum::<usize>(), 8000);
    assert!(tally.get("ok").copied().unwrap_or(0) > 1000);
    assert!(!tally.contains_key("R7"));
}

/// UNIT_A decodes to `encode_ref.UNIT_A`'s operands, and each instruction re-encodes.
#[test]
fn unit_a_decodes_as_the_reference_does() {
    let c = corpus();
    let a = bytes(c["unit_a"].as_str().expect("hex"));
    let decoded = validate_unit(&a).expect("UNIT_A passes");
    let want = c["unit_a_decoded"].as_array().expect("UNIT_A");
    assert_eq!(decoded.len(), want.len());
    for (i, (d, w)) in decoded.iter().zip(want).enumerate() {
        let operands: Vec<u64> =
            w[2].as_array().expect("operands").iter().map(|v| v.as_u64().expect("u64")).collect();
        assert_eq!(u64::from(d.mode), w[1].as_u64().expect("mode"), "pc {i}");
        assert_eq!(d.operands(), operands, "pc {i}");
        assert_eq!(
            encode_instr(d.opcode, d.mode, &operands).expect("encodes"),
            a[32 * i..32 * i + 32]
        );
    }
    let b = bytes(c["unit_b"].as_str().expect("hex"));
    assert_eq!(validate_unit(&b).expect("UNIT_B passes").len(), 100);
    assert_eq!(decoded.last().map(|d| d.opcode), Some(op::END));
}
