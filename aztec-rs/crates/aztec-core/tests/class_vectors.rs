//! The function leaf, private functions root and class id against VM rev 4's vectors
//! (`tests/data/e_vectors_v3.json`, a copy of leanVM-bake r4-merkle-t253 df5d5a506e
//! `docs/vm-rev4/e_vectors_v3.json`, from `e_ref.py class_section`; E-interface.md §3i): pq1-fr's
//! contract vector through the leaf, tree and class id, and a worked class from real code bytes,
//! every intermediate reproduced.
#![cfg(feature = "pq1fr")]

use aztec_core::Fr;
use aztec_core::class_validator::{
    CODE_KEY, FNLEAF_ABIV, K_FNLEAF, PrivateFunction, class_id, code_digest, fnleaf_raw,
    functions_root, program_id, program_ids, unit_span, validate_functions, validate_unit,
    validated_functions_root,
};
use aztec_core::hashing::{compute_contract_class_id, compute_private_functions_root};
use aztec_core::pq1fr::{self, Domain};
use serde_json::Value;

fn class_section() -> Value {
    let all: Value = serde_json::from_str(include_str!("data/e_vectors_v3.json")).expect("parses");
    all["class"].clone()
}

fn bytes(v: &Value) -> Vec<u8> {
    let hex = v.as_str().expect("a hex string").trim_start_matches("0x");
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
        .collect()
}

fn b32(v: &Value) -> [u8; 32] {
    bytes(v).try_into().expect("32 bytes")
}

/// A big-endian hex integer below the modulus, with or without its leading zeros.
fn fr(v: &Value) -> Fr {
    let digits = v.as_str().expect("a hex string").trim_start_matches("0x");
    let padded = format!("{digits:0>64}");
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).expect("hex");
    }
    Fr::from_be_bytes_canonical(&out).expect("below the modulus")
}

fn int(v: &Value) -> u64 {
    u64::from_str_radix(v.as_str().expect("a hex string").trim_start_matches("0x"), 16)
        .expect("hex")
}

/// pq1-fr's contract vector: its `(selector, program_id)` leaves, root and class id.
#[test]
fn the_pq1fr_contract_vector() {
    let c = &class_section()["contract"];
    let functions: Vec<(Fr, Fr)> = c["functions"]
        .as_array()
        .expect("functions")
        .iter()
        .map(|f| (fr(&f[0]), fr(&f[1])))
        .collect();
    for ((selector, pid), leaf) in functions.iter().zip(c["leaves"].as_array().expect("leaves")) {
        assert_eq!(pq1fr::hash2(Domain::PrivateFunctionLeaf, selector, pid), fr(leaf));
    }
    assert_eq!(c["leaves"].as_array().expect("leaves").len(), functions.len());
    let root = compute_private_functions_root(&functions);
    assert_eq!(root, fr(&c["fn_root"]));
    let id = compute_contract_class_id(
        &fr(&c["artifact_hash"]),
        &root,
        &fr(&c["public_bytecode_commitment"]),
    );
    assert_eq!(id, fr(&c["class_id"]));
}

/// The worked class: UNIT_A and UNIT_B's code bytes to the class id, through every intermediate.
#[test]
fn the_worked_class_from_code_bytes() {
    let w = &class_section()["worked"];
    assert_eq!(b32(&w["abiv"]), FNLEAF_ABIV);
    assert_eq!(b32(&w["keys"]["CODE"]), CODE_KEY);
    assert_eq!(b32(&w["keys"]["FNLEAF"]), K_FNLEAF);
    for (name, domain) in [
        ("PRIVATE_FUNCTION_LEAF", Domain::PrivateFunctionLeaf),
        ("PRIVATE_FUNCTIONS_NODE", Domain::PrivateFunctionsNode),
        ("CONTRACT_CLASS_ID", Domain::ContractClassId),
    ] {
        assert_eq!(&b32(&w["keys"][name]), domain.key(), "{name}");
    }

    let mut functions = Vec::new();
    for f in w["functions"].as_array().expect("functions") {
        let unit = f["unit"].as_str().expect("a name");
        let code = bytes(&f["code"]);
        assert_eq!(code.len() as u64, f["code_len"].as_u64().expect("a length"), "{unit}");
        assert_eq!(code.len().div_ceil(1024) as u64, f["n_chunks"].as_u64().expect("n"), "{unit}");
        let selector = u32::try_from(int(&f["selector"])).expect("a u32");
        let digest = code_digest(&code);
        assert_eq!(digest, b32(&f["code_digest"]), "{unit}");
        let span = unit_span(code.len());
        assert_eq!(span, int(&f["span"]), "{unit}");

        let mut preimage = Vec::from(FNLEAF_ABIV);
        preimage.extend_from_slice(&u64::from(selector).to_le_bytes());
        preimage.extend_from_slice(&span.to_le_bytes());
        preimage.extend_from_slice(&[0; 16]);
        preimage.extend_from_slice(&digest);
        assert_eq!(preimage, bytes(&f["fnleaf_preimage"]), "{unit}");
        let raw = fnleaf_raw(selector, span, &digest);
        assert_eq!(raw, *blake3::keyed_hash(&K_FNLEAF, &preimage).as_bytes(), "{unit}");
        assert_eq!(raw, b32(&f["fnleaf_raw"]), "{unit}");

        let pid = program_id(selector, &code);
        assert_eq!(pid, fr(&f["program_id_fr"]), "{unit}");
        assert_eq!(pq1fr::t253(&raw), pid, "{unit}");
        let leaf = pq1fr::hash2(Domain::PrivateFunctionLeaf, &Fr::from_u64(selector.into()), &pid);
        assert_eq!(leaf, fr(&f["leaf"]), "{unit}");
        // The vectors' code is encoding v2, which this validator's R1-R9 accept.
        let decoded = validate_unit(&code).expect("passes R1-R9");
        assert_eq!(decoded.len() * 32, code.len(), "{unit}");
        functions.push(PrivateFunction { selector: Fr::from_u64(selector.into()), code });
    }

    assert_eq!(validate_functions(&functions), Ok(()));
    let pids = program_ids(&functions).expect("u32 selectors");
    assert_eq!(pids.len(), 2);
    let root = functions_root(&functions).expect("fits");
    assert_eq!(root, fr(&w["fn_root"]));
    // The root does not depend on the functions' order.
    functions.reverse();
    assert_eq!(functions_root(&functions), Some(root));
    let (artifact, bytecode) = (fr(&w["artifact_hash"]), fr(&w["public_bytecode_commitment"]));
    assert_eq!(class_id(&artifact, &functions, &bytecode), Some(fr(&w["class_id"])));
    assert_eq!(validated_functions_root(&functions), Ok(root));
}
