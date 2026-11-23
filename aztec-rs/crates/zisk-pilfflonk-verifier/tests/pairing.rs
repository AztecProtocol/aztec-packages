//! The host's side of the guest's pairing check, against arkworks: the fixed lines, the Miller loop
//! with the guest's line normalization, and the witness of the residue check.
#![cfg(feature = "host")]

use std::cell::RefCell;

use ark_bn254::{Bn254, Fq12, G1Affine, G2Affine};
use ark_ec::AffineRepr;
use ark_ec::pairing::Pairing;
use ark_ff::{Field, One, PrimeField};
use aztec_crypto::advice::InPlace;
use aztec_crypto::{Fq, G1};
use zisk_pilfflonk_verifier::fixed::{LINES, N_LINES};
use zisk_pilfflonk_verifier::host::ArkworksPairing;
use zisk_pilfflonk_verifier::host_pairing::{
    easy_part, final_exponentiation, fp12_from_limbs, fp12_limbs, lambda, lines, lines_source,
    miller_loop, miller_product, residue_witness,
};
use zisk_pilfflonk_verifier::{G2_ONE, G2_X, PairingCheck, verify_program};

fn ark_point(p: &G1) -> G1Affine {
    G1Affine::new_unchecked(
        ark_bn254::Fq::from_be_bytes_mod_order(&p.x.to_be_bytes()),
        ark_bn254::Fq::from_be_bytes_mod_order(&p.y.to_be_bytes()),
    )
}

/// The two points the sample proof's pairing check is on.
fn sample_pairing_points() -> (G1, G1) {
    struct Recorder(ArkworksPairing, RefCell<Option<(G1, G1)>>);
    impl PairingCheck for Recorder {
        fn check(&self, p0: &G1, p1: &G1) -> bool {
            *self.1.borrow_mut() = Some((*p0, *p1));
            self.0.check(p0, p1)
        }
    }
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../l1-contracts/test/vendor/zisk/blake3_pilfflonk.json"
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let hex =
        |key: &str| hex::decode(json[key].as_str().unwrap().trim_start_matches("0x")).unwrap();
    let vk: [u8; 32] = hex("programVK").try_into().unwrap();
    let recorder = Recorder(ArkworksPairing::new(), RefCell::new(None));
    verify_program(&vk, &hex("publicValues"), &hex("proofBytes"), &recorder, &InPlace).unwrap();
    let points = recorder.1.borrow().unwrap();
    points
}

#[test]
fn committed_lines_are_current() {
    assert_eq!(include_str!("../src/fixed/lines.rs"), lines_source());
    assert_eq!(LINES[0].len(), N_LINES);
    assert_eq!(lines(&G2_ONE), LINES[0].to_vec());
    assert_eq!(lines(&G2_X), LINES[1].to_vec());
}

#[test]
fn miller_loop_with_fixed_lines_is_the_pairing() {
    let g = G1::GENERATOR;
    let three_g = G1Affine::generator() * ark_bn254::Fr::from(3u64);
    let p = {
        use ark_ec::CurveGroup;
        let a = three_g.into_affine();
        let (x, y) = a.xy().unwrap();
        G1 {
            x: Fq::from_be_bytes_canonical(&be(x)).unwrap(),
            y: Fq::from_be_bytes_canonical(&be(y)).unwrap(),
        }
    };
    for p in [g, p] {
        let f = miller_loop(&p, &LINES[0]);
        let expected = Bn254::pairing(ark_point(&p), G2Affine::generator()).0;
        assert_eq!(final_exponentiation(f), expected);
    }
}

fn be(v: ark_bn254::Fq) -> [u8; 32] {
    use ark_ff::BigInteger;
    v.into_bigint().to_bytes_be().try_into().unwrap()
}

#[test]
fn sample_pairing_has_a_residue_witness() {
    let (p0, p1) = sample_pairing_points();
    let f = miller_product(&p0, &p1);
    assert!(final_exponentiation(f).is_one());
    let c = residue_witness(&f).expect("the sample proof's pairing check holds");
    let m = easy_part(&f);
    assert_eq!(c.pow(lambda().to_u64_digits()), m);
    // c is in the cyclotomic subgroup: c^(p^4) · c = c^(p^2).
    let (mut c4, mut c2) = (c, c);
    c4.frobenius_map_in_place(4);
    c2.frobenius_map_in_place(2);
    assert_eq!(c4 * c, c2);
    assert_eq!(fp12_from_limbs(&fp12_limbs(&c)), c);
}

#[test]
fn no_witness_for_a_failing_pairing() {
    let (p0, p1) = sample_pairing_points();
    let f = miller_product(&p0.neg(), &p1);
    assert!(!final_exponentiation(f).is_one());
    assert!(residue_witness(&f).is_none());
    let _ = Fq12::one();
}

#[test]
fn exponent_naf_is_six_x_plus_two() {
    use zisk_pilfflonk_verifier::fixed::EXPONENT_NAF;
    let value: i128 = EXPONENT_NAF.iter().enumerate().map(|(i, d)| i128::from(*d) << i).sum();
    assert_eq!(value, 6 * 4965661367192848881 + 2);
    assert!(EXPONENT_NAF.windows(2).all(|w| w[0] == 0 || w[1] == 0));
}

#[test]
fn miller_loop_with_the_keys_lines_is_the_pairing_with_x2() {
    use ark_bn254::{Fq as ArkFq, Fq2};
    use ark_ff::BigInt;
    let fq = |l: &[u64; 4]| ArkFq::from_bigint(BigInt(*l)).unwrap();
    let x2 = G2Affine::new_unchecked(
        Fq2::new(fq(&G2_X[0]), fq(&G2_X[1])),
        Fq2::new(fq(&G2_X[2]), fq(&G2_X[3])),
    );
    let p = G1::GENERATOR;
    let f = miller_loop(&p, &LINES[1]);
    assert_eq!(final_exponentiation(f), Bn254::pairing(ark_point(&p), x2).0);
}
