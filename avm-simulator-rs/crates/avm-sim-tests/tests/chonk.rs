//! The Chonk verifier against real proofs: the committed vectors always (`testdata/chonk` with
//! Poseidon2 transcripts, `testdata/chonk-keccak` with Keccak ones, `testdata/chonk-sha256` with
//! SHA-256 ones), and every flow of a directory made by `scripts/gen_chonk_vectors.sh` when
//! `AVM_SIM_CHONK_VECTORS_DIR` names one, with the transcript `BB_CHONK_TRANSCRIPT` selects.

use std::path::Path;

use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_chonk::proof::fields_from_bytes;
use avm_sim_chonk::{HidingVk, Oracle, verify};
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::InPlace;
use avm_sim_tests::{read, testdata_dir};

/// The transcript of the committed vectors in `testdata/chonk`.
const P2: Oracle = Oracle::Poseidon2;

fn load(dir: &Path) -> (HidingVk, Vec<Fr>) {
    let vk = HidingVk::from_bytes(&read(&dir.join("vk")))
        .unwrap_or_else(|e| panic!("{}: bad VK: {e:?}", dir.display()));
    let proof = fields_from_bytes(&read(&dir.join("proof")))
        .unwrap_or_else(|e| panic!("{}: bad proof: {e:?}", dir.display()));
    (vk, proof)
}

const PRIVATE_ONLY: &str = "ecdsar1+transfer_0_recursions+sponsored_fpc";
const PUBLIC: &str = "ecdsar1+transfer_0_recursions+private_fpc";

/// The committed vectors' directories, each with its transcript's oracle: the same two flows
/// proved with each `BB_CHONK_TRANSCRIPT`.
const COMMITTED: [(&str, Oracle); 3] =
    [("chonk", P2), ("chonk-keccak", Oracle::Keccak), ("chonk-sha256", Oracle::Sha256)];

/// The oracles but `oracle`.
fn others(oracle: Oracle) -> impl Iterator<Item = Oracle> {
    Oracle::ALL.into_iter().filter(move |o| *o != oracle)
}

/// Each committed vector verifies with its transcript's oracle and with no other.
#[test]
fn committed_vectors_verify_with_their_transcripts_only() {
    for (dir, oracle) in COMMITTED {
        for flow in [PRIVATE_ONLY, PUBLIC] {
            let (vk, proof) = load(&testdata_dir().join(dir).join(flow));
            let reduced = verify(&vk, &proof, oracle, &ArkworksPairing::new(), &InPlace);
            assert!(reduced.is_ok(), "{dir}/{flow}: {:?}", reduced.err());
            for other in others(oracle) {
                let verdict = verify(&vk, &proof, other, &ArkworksPairing::new(), &InPlace);
                assert!(verdict.is_err(), "{dir}/{flow}: accepted with the {other:?} transcript");
            }
        }
    }
}

/// The two flows proved with the programs' transcript (`testdata/chonk-sha256`) verify as a batch,
/// as the programs verify them.
#[test]
fn the_programs_transcript_vectors_verify_as_a_batch() {
    assert_eq!(avm_sim_chonk::PROGRAM_ORACLE, Oracle::Sha256);
    let dir = |flow: &str| testdata_dir().join("chonk-sha256").join(flow);
    let files: Vec<_> = [PRIVATE_ONLY, PUBLIC]
        .map(|flow| (read(&dir(flow).join("vk")), read(&dir(flow).join("proof"))))
        .into();
    let batch: Vec<_> = files.iter().map(|(vk, proof)| (vk.as_slice(), proof.as_slice())).collect();
    let oracle = avm_sim_chonk::PROGRAM_ORACLE;
    let digest =
        avm_sim_chonk::batch::verify_encoded(&batch, oracle, &ArkworksPairing::new(), &InPlace);
    assert!(digest.is_ok(), "{:?}", digest.err());
}

/// Segment offsets: the merge, ECCVM, TripleIPA and joint segments have fixed lengths and end the
/// proof; the hiding kernel's Oink (public inputs, then 12 commitments) takes the rest.
fn segment_start(proof: &[Fr], segment: &str) -> usize {
    let merge = proof.len() - (41 + 556 + 70 + 478);
    match segment {
        "oink" => 0,
        "merge" => merge,
        "eccvm" => merge + 41,
        "joint" => merge + 41 + 556 + 70,
        _ => unreachable!(),
    }
}

fn flip_low_bit(proof: &mut [Fr], at: usize) {
    let mut limbs = proof[at].to_canonical_limbs();
    limbs[0] ^= 1;
    proof[at] = Fr::from_canonical_limbs(limbs).expect("still below the modulus");
}

/// Proofs that must be rejected, each with what was changed: a scalar of each segment that has
/// one (its low bit, so it stays a valid field element and a check rejects it, not decoding), a
/// kernel public input, and a commitment replaced by its negation (still on the curve).
fn tampered(proof: &[Fr]) -> Vec<(&'static str, Vec<Fr>)> {
    let num_public_inputs = proof.len() - 48 - (41 + 556 + 70 + 478);
    let mut variants = Vec::new();
    for (name, segment, offset) in [
        ("merge evaluation", "merge", 20),
        ("ECCVM Libra sum", "eccvm", 180),
        ("joint Libra sum", "joint", 52),
        ("kernel public input", "oink", 0),
    ] {
        let mut p = proof.to_vec();
        flip_low_bit(&mut p, segment_start(proof, segment) + offset);
        variants.push((name, p));
    }
    // The y coordinate of the Oink's first commitment, `w_l`, as two limbs split at bit 136.
    let mut p = proof.to_vec();
    let y = num_public_inputs + 2;
    let limb = |f: Fr| f.to_canonical_limbs();
    let (lo, hi) = (limb(p[y]), limb(p[y + 1]));
    let y_value = avm_sim_crypto::Fq::from_canonical_limbs([
        lo[0],
        lo[1],
        lo[2] | (hi[0] << 8),
        (hi[0] >> 56) | (hi[1] << 8),
    ])
    .expect("a canonical coordinate");
    let neg = (-y_value).to_canonical_limbs();
    p[y] = Fr::from_canonical_limbs([neg[0], neg[1], neg[2] & 0xff, 0]).expect("136 bits");
    p[y + 1] = Fr::from_canonical_limbs([(neg[2] >> 8) | (neg[3] << 56), neg[3] >> 8, 0, 0])
        .expect("118 bits");
    variants.push(("negated commitment", p));
    variants
}

#[test]
fn tampered_proofs_are_rejected() {
    for flow in [PRIVATE_ONLY, PUBLIC] {
        let (vk, proof) = load(&testdata_dir().join("chonk").join(flow));
        for (name, bad) in tampered(&proof) {
            assert_ne!(bad, proof);
            let verdict = verify(&vk, &bad, P2, &ArkworksPairing::new(), &InPlace);
            assert!(verdict.is_err(), "{flow}: {name} was accepted");
            eprintln!("{flow}: {name}: {:?}", verdict.err());
        }
    }
}

#[test]
fn another_kinds_vk_is_rejected() {
    let (private_vk, private_proof) = load(&testdata_dir().join("chonk").join(PRIVATE_ONLY));
    let (public_vk, public_proof) = load(&testdata_dir().join("chonk").join(PUBLIC));
    assert!(verify(&public_vk, &private_proof, P2, &ArkworksPairing::new(), &InPlace).is_err());
    assert!(verify(&private_vk, &public_proof, P2, &ArkworksPairing::new(), &InPlace).is_err());
}

#[test]
fn malformed_proofs_are_errors() {
    let (vk, proof) = load(&testdata_dir().join("chonk").join(PRIVATE_ONLY));
    assert!(verify(&vk, &proof[..proof.len() - 1], P2, &ArkworksPairing::new(), &InPlace).is_err());
    assert!(verify(&vk, &proof[..100], P2, &ArkworksPairing::new(), &InPlace).is_err());
    let mut bytes = read(&testdata_dir().join("chonk").join(PRIVATE_ONLY).join("proof"));
    bytes[32 * 1400] = 0xff;
    assert!(fields_from_bytes(&bytes).is_err());
}

/// The environment variable naming a directory of vectors made by `scripts/gen_chonk_vectors.sh`.
const VECTORS_DIR_VAR: &str = "AVM_SIM_CHONK_VECTORS_DIR";

#[test]
fn generated_vectors_verify() {
    let Some(dir) = std::env::var_os(VECTORS_DIR_VAR) else {
        eprintln!(
            "{VECTORS_DIR_VAR} is not set: skipping the generated Chonk vectors (see scripts/gen_chonk_vectors.sh)"
        );
        return;
    };
    let mut flows: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", Path::new(&dir).display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.join("proof").is_file() && path.join("vk").is_file())
        .collect();
    flows.sort();
    assert!(!flows.is_empty(), "no vectors in {}", Path::new(&dir).display());
    let oracle = avm_sim_chonk::host::oracle_from_env();
    for flow in &flows {
        let (vk, proof) = load(flow);
        let verdict = verify(&vk, &proof, oracle, &ArkworksPairing::new(), &InPlace);
        assert!(verdict.is_ok(), "{}: {:?}", flow.display(), verdict.err());
        for other in others(oracle) {
            let verdict = verify(&vk, &proof, other, &ArkworksPairing::new(), &InPlace);
            assert!(verdict.is_err(), "{}: accepted with the {other:?} transcript", flow.display());
        }
        eprintln!("ok {}", flow.display());
    }
}

#[test]
fn the_embedded_vks_are_the_vectors() {
    use avm_sim_chonk::verifier::EMBEDDED_VKS;
    for ((embedded, _), flow) in EMBEDDED_VKS.iter().zip([PRIVATE_ONLY, PUBLIC]) {
        let vk = read(&testdata_dir().join("chonk").join(flow).join("vk"));
        assert!(
            *embedded == vk.as_slice(),
            "{flow}: copy its vk to crates/avm-sim-chonk/vks and its hash to EMBEDDED_VKS"
        );
    }
}

#[test]
fn a_batch_is_checked_with_one_aggregated_pairing() {
    use avm_sim_chonk::pairing_points;
    let files = |flow: &str| {
        let dir = testdata_dir().join("chonk").join(flow);
        (read(&dir.join("vk")), read(&dir.join("proof")))
    };
    let (a, b) = (files(PRIVATE_ONLY), files(PUBLIC));
    let batch = [
        (a.0.as_slice(), a.1.as_slice()),
        (b.0.as_slice(), b.1.as_slice()),
        (a.0.as_slice(), a.1.as_slice()),
    ];
    let digest =
        avm_sim_chonk::batch::verify_encoded(&batch, P2, &ArkworksPairing::new(), &InPlace);
    assert!(digest.is_ok(), "{:?}", digest.err());

    let vectors: Vec<(HidingVk, Vec<Fr>)> = [PRIVATE_ONLY, PUBLIC, PRIVATE_ONLY]
        .iter()
        .map(|flow| load(&testdata_dir().join("chonk").join(flow)))
        .collect();
    let mut reduced: Vec<_> = vectors
        .iter()
        .map(|(vk, proof)| avm_sim_chonk::reduce(vk, proof, P2, &InPlace).expect("reduces"))
        .collect();
    assert_eq!(avm_sim_chonk::batch::digest(&reduced), digest.unwrap_or_default());

    let pairing = ArkworksPairing::new();
    let check = |reduced: &[avm_sim_chonk::Reduced]| {
        let terms: Vec<_> =
            vectors.iter().zip(reduced).map(|((vk, _), r)| (vk, &r.pairing_terms)).collect();
        pairing_points(&terms, P2, &InPlace).check(&pairing)
    };
    assert!(check(&reduced));
    // One proof's joint KZG quotient with the opposite sign in P1 only: no longer a valid opening.
    reduced[1].pairing_terms.p1_scalars[2] = -reduced[1].pairing_terms.p1_scalars[2];
    assert!(!check(&reduced));
    reduced[1].pairing_terms.p1_scalars[2] = -reduced[1].pairing_terms.p1_scalars[2];
    // The merge's.
    reduced[2].pairing_terms.p1_scalars[1] = -reduced[2].pairing_terms.p1_scalars[1];
    assert!(!check(&reduced));
}

/// The deferred reduction ([`avm_sim_chonk::reduce_deferred`]) is the in-place one but for the
/// TripleIPA claim's commitments, whose terms combine to the in-place claim's.
#[test]
fn the_deferred_reduction_is_the_in_place_one() {
    for (dir, oracle) in COMMITTED {
        for flow in [PRIVATE_ONLY, PUBLIC] {
            let (vk, proof) = load(&testdata_dir().join(dir).join(flow));
            let in_place = avm_sim_chonk::reduce(&vk, &proof, oracle, &InPlace).expect("reduces");
            let deferred =
                avm_sim_chonk::reduce_deferred(&vk, &proof, oracle, &InPlace).expect("reduces");
            let terms = &deferred.triple_ipa.claim;
            assert_eq!(terms.claim(terms.commitments(&InPlace)), in_place.triple_ipa.claim);
            assert_eq!(deferred.triple_ipa.proof, in_place.triple_ipa.proof);
            assert_eq!(deferred.pairing_terms, in_place.pairing_terms);
            assert_eq!(deferred.public_inputs, in_place.public_inputs);
            assert_eq!(deferred.hiding_kernel_io, in_place.hiding_kernel_io);
        }
    }
}
