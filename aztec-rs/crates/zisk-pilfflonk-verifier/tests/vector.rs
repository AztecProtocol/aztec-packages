//! The release's sample proof (`l1-contracts/test/vendor/zisk/blake3_pilfflonk.json`) verifies, and
//! proofs with a changed byte, public value or program key do not.
#![cfg(feature = "host")]

use aztec_crypto::advice::InPlace;
use zisk_pilfflonk_verifier::host::ArkworksPairing;
use zisk_pilfflonk_verifier::{Error, PROOF_BYTES, PUBLIC_VALUES_BYTES, verify_program};

struct Vector {
    program_vk: [u8; 32],
    public_values: Vec<u8>,
    proof: Vec<u8>,
}

fn hex(value: &serde_json::Value, key: &str) -> Vec<u8> {
    let s = value[key].as_str().unwrap();
    hex::decode(s.strip_prefix("0x").unwrap()).unwrap()
}

fn vector() -> Vector {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../l1-contracts/test/vendor/zisk/blake3_pilfflonk.json"
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(hex(&json, "rootCVadcopFinal"), zisk_pilfflonk_verifier::ROOT_C_VADCOP_FINAL);
    let v = Vector {
        program_vk: hex(&json, "programVK").try_into().unwrap(),
        public_values: hex(&json, "publicValues"),
        proof: hex(&json, "proofBytes"),
    };
    assert_eq!(v.public_values.len(), PUBLIC_VALUES_BYTES);
    assert_eq!(v.proof.len(), PROOF_BYTES);
    v
}

fn run(v: &Vector) -> Result<(), Error> {
    verify_program(&v.program_vk, &v.public_values, &v.proof, &ArkworksPairing::new(), &InPlace)
}

#[test]
fn sample_proof_verifies() {
    assert_eq!(run(&vector()), Ok(()));
}

#[test]
fn changed_proof_bytes_are_rejected() {
    // A byte of the first commitment's y, of an evaluation (the first of the proof, and one in
    // the middle), of `inv`, and of `invZh`.
    for at in [64 + 40, 576 + 5, 576 + 32 * 90 + 31, 6688 + 17, 6720 + 31] {
        let mut v = vector();
        v.proof[at] ^= 1;
        assert!(run(&v).is_err(), "byte {at}");
    }
}

/// `[W']` replaced by another point of the curve, which the transcript does not absorb: only the
/// pairing check notices.
#[test]
fn changed_w_prime_fails_the_pairing() {
    let mut v = vector();
    let at = 8 * 64;
    v.proof[at..at + 31].fill(0);
    v.proof[at + 31] = 1;
    v.proof[at + 32..at + 63].fill(0);
    v.proof[at + 63] = 2;
    assert_eq!(run(&v), Err(Error::Pairing));
}

#[test]
fn changed_public_value_is_rejected() {
    let mut v = vector();
    v.public_values[0] ^= 1;
    assert!(run(&v).is_err());
}

#[test]
fn changed_program_vk_is_rejected() {
    let mut v = vector();
    v.program_vk[31] ^= 1;
    assert!(run(&v).is_err());
}

#[test]
fn wrong_lengths_are_rejected() {
    let v = vector();
    let pairing = ArkworksPairing::new();
    assert_eq!(
        verify_program(&v.program_vk, &v.public_values[1..], &v.proof, &pairing, &InPlace),
        Err(Error::Length)
    );
    assert_eq!(
        verify_program(&v.program_vk, &v.public_values, &v.proof[1..], &pairing, &InPlace),
        Err(Error::Length)
    );
}
