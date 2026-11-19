//! The Keccak UltraHonk rollup verifier against real proofs: the committed vectors of
//! `testdata/honk`, made by `scripts/gen_honk_vectors.sh`.

use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::InPlace;
use avm_sim_honk::codec::{Word, words};
use avm_sim_honk::{HonkVk, verify};
use avm_sim_tests::{read, testdata_dir};

const PRIVATE_ONLY: &str = "private-only";
const PUBLIC: &str = "public";

struct Vector {
    vk_bytes: Vec<u8>,
    vk: HonkVk,
    public_inputs: Vec<Word>,
    proof: Vec<Word>,
}

fn load(kind: &str) -> Vector {
    let dir = testdata_dir().join("honk").join(kind);
    let vk_bytes = read(&dir.join("vk"));
    let vk = HonkVk::from_bytes(&vk_bytes).unwrap_or_else(|e| panic!("{kind}: bad VK: {e:?}"));
    let decode = |name: &str| words(&read(&dir.join(name))).expect("whole words").to_vec();
    Vector { vk_bytes, vk, public_inputs: decode("public_inputs"), proof: decode("proof") }
}

fn verifies(v: &Vector, public_inputs: &[Word], proof: &[Word]) -> Result<(), String> {
    verify(&v.vk, public_inputs, proof, &ArkworksPairing::new(), &InPlace)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

#[test]
fn vk_hashes_match_bb() {
    for kind in [PRIVATE_ONLY, PUBLIC] {
        let v = load(kind);
        let bb_hash = read(&testdata_dir().join("honk").join(kind).join("vk_hash"));
        assert_eq!(v.vk.hash.to_be_bytes().as_slice(), bb_hash.as_slice(), "{kind}");
    }
}

#[test]
fn committed_vectors_verify() {
    for kind in [PRIVATE_ONLY, PUBLIC] {
        let v = load(kind);
        let reduced = verify(&v.vk, &v.public_inputs, &v.proof, &ArkworksPairing::new(), &InPlace)
            .unwrap_or_else(|e| panic!("{kind}: {e:?}"));
        assert_eq!(reduced.public_inputs.len(), v.public_inputs.len());
        // The wrapper circuits' last public input is the Chonk VK hash they verified against.
        assert_ne!(*reduced.public_inputs.last().expect("non-empty"), Fr::ZERO);
        assert_eq!(reduced.ipa_proof.len(), 64);
        // The pairing check the wrapper's in-circuit Chonk verification deferred holds by itself.
        assert!(reduced.rollup_io.pairing_points.check(&ArkworksPairing::new()), "{kind}");
    }
}

fn flip_low_bit(word: &mut Word) {
    word[31] ^= 1;
}

/// A scalar of the proof (its low bit, so it stays canonical and a check rejects it), a public
/// input of the circuit, and commitments replaced by their negation (still on the curve): `w_l`,
/// which the sumcheck's challenges depend on, and KZG's quotient, which only the pairing checks.
#[test]
fn tampered_proofs_are_rejected() {
    for kind in [PRIVATE_ONLY, PUBLIC] {
        let v = load(kind);
        // RollupIO (14), then w_l, w_r, w_o, lookup counts and tags, w_4, lookup inverses and
        // z_perm (16 words), then the first sumcheck univariate.
        let sumcheck_start = 14 + 16;
        let mut scalar = v.proof.clone();
        flip_low_bit(&mut scalar[sumcheck_start + 3]);
        let mut public_input = v.public_inputs.clone();
        flip_low_bit(&mut public_input[0]);
        let negate_y = |at: usize| {
            let mut p = v.proof.clone();
            let y = avm_sim_crypto::Fq::from_be_bytes_canonical(&p[at]).expect("canonical");
            p[at] = (-y).to_be_bytes();
            p
        };
        let negated_w_l = negate_y(14 + 1);
        // KZG's W ends the Honk proof, before the 64 words of the IPA proof.
        let negated_w = negate_y(v.proof.len() - 64 - 1);

        for (name, public_inputs, proof) in [
            ("sumcheck scalar", &v.public_inputs, &scalar),
            ("public input", &public_input, &v.proof),
            ("negated w_l", &v.public_inputs, &negated_w_l),
            ("negated KZG quotient", &v.public_inputs, &negated_w),
        ] {
            let verdict = verifies(&v, public_inputs, proof);
            assert!(verdict.is_err(), "{kind}: {name} was accepted");
            eprintln!("{kind}: {name}: {}", verdict.unwrap_err());
        }
    }
}

#[test]
fn another_circuits_vk_is_rejected() {
    let private = load(PRIVATE_ONLY);
    let public = load(PUBLIC);
    let swap = |vk: &Vector, of: &Vector| {
        verify(&vk.vk, &of.public_inputs, &of.proof, &ArkworksPairing::new(), &InPlace)
    };
    assert!(swap(&public, &private).is_err());
    assert!(swap(&private, &public).is_err());
}

#[test]
fn malformed_inputs_are_errors() {
    let v = load(PRIVATE_ONLY);
    assert!(verifies(&v, &v.public_inputs, &v.proof[..v.proof.len() - 1]).is_err());
    assert!(verifies(&v, &v.public_inputs[1..], &v.proof).is_err());
    let mut bad = v.proof.clone();
    bad[40] = [0xff; 32];
    assert!(verifies(&v, &v.public_inputs, &bad).is_err());
    assert!(HonkVk::from_bytes(&v.vk_bytes[..v.vk_bytes.len() - 32]).is_err());
}

#[test]
fn a_batch_is_checked_with_one_aggregated_pairing() {
    use avm_sim_honk::batch::{digest, verify_encoded};
    use avm_sim_honk::{pairing_points, reduce};
    let files = |kind: &str| {
        let dir = testdata_dir().join("honk").join(kind);
        (read(&dir.join("vk")), read(&dir.join("public_inputs")), read(&dir.join("proof")))
    };
    let (a, b) = (files(PRIVATE_ONLY), files(PUBLIC));
    let batch = [
        (a.0.as_slice(), a.1.as_slice(), a.2.as_slice()),
        (b.0.as_slice(), b.1.as_slice(), b.2.as_slice()),
        (a.0.as_slice(), a.1.as_slice(), a.2.as_slice()),
    ];
    let batch_digest = verify_encoded(&batch, &ArkworksPairing::new(), &InPlace)
        .unwrap_or_else(|e| panic!("{e:?}"));

    let vectors: Vec<Vector> =
        [PRIVATE_ONLY, PUBLIC, PRIVATE_ONLY].iter().map(|k| load(k)).collect();
    let mut reduced: Vec<_> = vectors
        .iter()
        .map(|v| reduce(&v.vk, &v.public_inputs, &v.proof, &InPlace).expect("reduces"))
        .collect();
    assert_eq!(digest(&reduced), batch_digest);

    let pairing = ArkworksPairing::new();
    let check = |reduced: &[avm_sim_honk::Reduced]| {
        let terms: Vec<_> =
            vectors.iter().zip(reduced).map(|(v, r)| (&v.vk, &r.pairing_terms)).collect();
        pairing_points(&terms, &InPlace).check(&pairing)
    };
    assert!(check(&reduced));
    // One proof's KZG quotient with the opposite sign in P1 only: no longer a valid opening.
    reduced[1].pairing_terms.p1_scalars[1] = -reduced[1].pairing_terms.p1_scalars[1];
    assert!(!check(&reduced));
}
