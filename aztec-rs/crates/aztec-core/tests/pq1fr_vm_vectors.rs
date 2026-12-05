//! pq1-fr against the leanVM rev 4 VM's exported vectors (`tests/data/vm_e_vectors_v3.json`, from leanVM-bake
//! `docs/vm-rev4/e_vectors_v3.json`): every VM domain that pq1-fr also defines must use the same key and give the
//! same truncated output, and the VM's leaf slots and siloing chain must match the hashing helpers.
#![cfg(feature = "pq1fr")]

use aztec_core::Fr;
use aztec_core::hashing::{compute_leaf_slot, make_unique_note_hash, silo_note_hash, silo_nullifier};
use aztec_core::pq1fr::{self, Domain};
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("data/vm_e_vectors_v3.json")).expect("parses the vectors")
}

fn unhex32(s: &str) -> [u8; 32] {
    let s = s.trim_start_matches("0x");
    let padded = format!("{s:0>64}");
    std::array::from_fn(|i| u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).expect("hex"))
}

fn fr_be(v: &Value) -> Fr {
    Fr::from_be_bytes_canonical(&unhex32(v.as_str().expect("hex"))).expect("below the modulus")
}

fn fr_le(bytes: &[u8]) -> Fr {
    let mut be: [u8; 32] = bytes.try_into().expect("32 bytes");
    be.reverse();
    Fr::from_be_bytes_canonical(&be).expect("below the modulus")
}

#[test]
fn shared_domains_match_the_vm() {
    let v = vectors();
    let mut checked = Vec::new();
    for e in v["domains"].as_array().expect("domains") {
        let name = e["domain"].as_str().expect("name");
        let Some(domain) = Domain::ALL.iter().copied().find(|d| d.name() == name) else { continue };
        assert_eq!(domain.key(), &unhex32(e["key"].as_str().unwrap()), "{name} key");
        let preimage = unhex32_vec(e["preimage"].as_str().unwrap());
        let inputs: Vec<Fr> = preimage.chunks(32).map(fr_le).collect();
        assert_eq!(pq1fr::raw(domain, &inputs), unhex32(e["raw"].as_str().unwrap()), "{name} raw");
        assert_eq!(pq1fr::hash(domain, &inputs), fr_le(&unhex32(e["t253"].as_str().unwrap())), "{name} t253");
        checked.push(name.to_string());
    }
    assert_eq!(checked.len(), 17, "shared domains checked: {checked:?}");
}

fn unhex32_vec(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex")).collect()
}

#[test]
fn leaf_slots_match_the_vm() {
    let v = vectors();
    for e in v["leaf_slot"].as_array().expect("leaf_slot") {
        assert_eq!(compute_leaf_slot(&fr_be(&e["address"]), &fr_be(&e["storage_slot"])), fr_be(&e["Field"]));
    }
}

#[test]
fn silo_chain_matches_the_vm() {
    let v = vectors();
    let s = &v["pq1fr_silo"];
    let contract = fr_be(&s["contract"]);
    let siloed = silo_note_hash(&contract, &fr_be(&s["inner_note_hash"]));
    assert_eq!(siloed, fr_be(&s["siloed_note_hash"]));
    let index = s["index"].as_u64().expect("index");
    assert_eq!(make_unique_note_hash(&siloed, &fr_be(&s["first_nullifier"]), index), fr_be(&s["unique_note_hash"]));
    assert_eq!(silo_nullifier(&contract, &fr_be(&s["inner_nullifier"])), fr_be(&s["siloed_nullifier"]));
    assert_eq!(compute_leaf_slot(&contract, &fr_be(&s["storage_slot"])), fr_be(&s["leaf_slot"]));
}
