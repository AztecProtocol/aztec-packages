//! Turbo's pq1-fr hashing against the VM rev 4 vectors (leanVM-bake r4-estream-on-g8fix baa5709c8a,
//! `docs/vm-rev4/e_vectors_v3.json`, copied to `data/vm_rev4_e_vectors_v3.json`): every key the VM
//! shares with Turbo's `Domain`, each shared domain's preimage, raw digest and T253 output, the leaf
//! slots, the siloing chain and the protocol nullifier. The VM's own domains (statement, effects,
//! code, ...) are not Turbo's and are listed, not checked.
#![cfg(feature = "pq1fr")]

use aztec_core::Fr;
use aztec_core::hashing::{
    compute_leaf_slot, compute_protocol_nullifier, make_unique_note_hash, silo_note_hash,
    silo_nullifier,
};
use aztec_core::pq1fr::{self, Domain};
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("data/vm_rev4_e_vectors_v3.json")).expect("parses")
}

fn bytes(hex: &str) -> Vec<u8> {
    let hex = hex.trim_start_matches("0x");
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

/// A big-endian hex integer below the modulus.
fn fr(v: &Value) -> Fr {
    let digits = v.as_str().expect("hex").trim_start_matches("0x");
    let padded = format!("{digits:0>64}");
    Fr::from_be_bytes_canonical(&bytes(&padded).try_into().unwrap()).expect("canonical")
}

/// A 32-byte little-endian encoding.
fn fr_le(b: &[u8]) -> Fr {
    let mut be: [u8; 32] = b.try_into().unwrap();
    be.reverse();
    Fr::from_be_bytes_canonical(&be).expect("canonical")
}

fn domain(name: &str) -> Option<Domain> {
    Domain::ALL.into_iter().find(|d| d.name() == name)
}

#[test]
fn shared_keys_match_and_vm_only_domains_are_listed() {
    let v = vectors();
    assert_eq!(v["v3"]["prefix"].as_str(), Some("aztec-pq/fr1/"));
    let mut shared = 0;
    let mut vm_only = Vec::new();
    for (name, key) in v["keys"].as_object().unwrap() {
        match domain(name) {
            Some(d) => {
                assert_eq!(d.key().as_slice(), bytes(key.as_str().unwrap()), "{name}");
                shared += 1;
            }
            None => vm_only.push(name.clone()),
        }
    }
    println!("shared keys: {shared}; VM-only: {vm_only:?}");
    assert!(shared >= 20, "{shared}");
}

#[test]
fn shared_domains_hash_the_vm_preimages_alike() {
    let v = vectors();
    let mut checked = 0;
    for case in v["domains"].as_array().unwrap() {
        let name = case["domain"].as_str().unwrap();
        let Some(d) = domain(name) else { continue };
        assert_eq!(d.key().as_slice(), bytes(case["key"].as_str().unwrap()), "{name}");
        let pre = bytes(case["preimage"].as_str().unwrap());
        assert_eq!(pre.len() % 32, 0, "{name}");
        let inputs: Vec<Fr> = pre.chunks(32).map(fr_le).collect();
        let raw = pq1fr::raw(d, &inputs);
        assert_eq!(raw.as_slice(), bytes(case["raw"].as_str().unwrap()), "{name} raw");
        let t = pq1fr::t253(&raw);
        assert_eq!(t, fr_le(&bytes(case["t253"].as_str().unwrap())), "{name} t253");
        assert_eq!(pq1fr::hash(d, &inputs), t, "{name} hash");
        checked += 1;
    }
    println!("domains checked: {checked}");
    assert!(checked >= 15, "{checked}");
}

#[test]
fn leaf_slots_silos_and_protocol_nullifiers_agree() {
    let v = vectors();
    for case in v["leaf_slot"].as_array().unwrap() {
        assert_eq!(
            compute_leaf_slot(&fr(&case["address"]), &fr(&case["storage_slot"])),
            fr(&case["Field"])
        );
    }
    let s = &v["pq1fr_silo"];
    let contract = fr(&s["contract"]);
    let siloed = silo_note_hash(&contract, &fr(&s["inner_note_hash"]));
    assert_eq!(siloed, fr(&s["siloed_note_hash"]));
    let index = s["index"].as_u64().unwrap();
    assert_eq!(
        make_unique_note_hash(&siloed, &fr(&s["first_nullifier"]), index),
        fr(&s["unique_note_hash"])
    );
    assert_eq!(silo_nullifier(&contract, &fr(&s["inner_nullifier"])), fr(&s["siloed_nullifier"]));
    assert_eq!(compute_leaf_slot(&contract, &fr(&s["storage_slot"])), fr(&s["leaf_slot"]));
    for case in v["protocol_nullifier"]["vectors"].as_array().unwrap() {
        let pn = compute_protocol_nullifier(
            &fr(&case["origin"]),
            &fr(&case["chain_id"]),
            &fr(&case["version"]),
            &fr(&case["salt"]),
        );
        assert_eq!(pn, fr(&case["protocol_nullifier"]), "{}", case["name"]);
    }
    let tx = &v["v3"]["tx_request"];
    let pn = compute_protocol_nullifier(
        &fr(&tx["origin"]),
        &fr(&tx["chain_id"]),
        &fr(&tx["version"]),
        &fr(&tx["salt"]),
    );
    assert_eq!(pn, fr(&v["v3"]["protocol_nullifier"]));
}
