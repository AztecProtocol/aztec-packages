//! The route with leanvm-bake's verifier on real leanVM proofs: the fixtures of leanvm-bake's
//! `aztec_turbo/fixture`, in the directory `AZTEC_LEANVM_FIXTURES` names (`bytecode/{private,
//! public}.bin`, `proofs/tx-synth<s>-<kind>.{pis,proof,plain.proof}`). Without it, the tests say
//! so and pass.

use std::path::{Path, PathBuf};
use std::time::Instant;

use aztec_crypto::advice::InPlace;
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Route};
use aztec_epoch_leanvm::{
    LeanVmEpoch, LeanVmTx, LeanVmVerifier, PROOF_DOES_NOT_DECODE, PROOF_REJECTED, TxProofVerifier,
    decode_fields, statement_digest, tx_base_output,
};

pub fn fixtures() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("AZTEC_LEANVM_FIXTURES")?);
    dir.join("bytecode/private.bin").is_file().then_some(dir)
}

fn verifier(dir: &Path) -> LeanVmVerifier {
    let read = |name: &str| std::fs::read(dir.join("bytecode").join(name)).unwrap();
    LeanVmVerifier::from_bytes(&read("private.bin"), &read("public.bin")).unwrap()
}

fn name(kind: TxKind) -> &'static str {
    match kind {
        TxKind::Private => "private",
        TxKind::Public => "public",
    }
}

/// A synthetic fixture: its kernel public inputs' frame, its ZK proof and its plain proof.
fn fixture(dir: &Path, seed: u32, kind: TxKind) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let file = |ext: &str| {
        std::fs::read(dir.join(format!("proofs/tx-synth{seed}-{}.{ext}", name(kind)))).unwrap()
    };
    (file("pis"), file("proof"), file("plain.proof"))
}

fn reduce<V: TxProofVerifier>(
    route: &LeanVmEpoch<V>,
    kind: TxKind,
    pis: &[u8],
    proof: &[u8],
) -> Result<Vec<aztec_crypto::Fr>, EpochError> {
    route.reduce(&LeanVmTx { public_inputs: pis, proof }, kind, &InPlace).map(|(output, ())| output)
}

#[test]
fn real_zk_proofs_reduce_to_the_tx_base_output() {
    let Some(dir) = fixtures() else {
        eprintln!("AZTEC_LEANVM_FIXTURES is not set: skipped");
        return;
    };
    let route = LeanVmEpoch { verifier: verifier(&dir) };
    for seed in [0, 1] {
        for kind in [TxKind::Private, TxKind::Public] {
            let (pis, proof, _) = fixture(&dir, seed, kind);
            let started = Instant::now();
            let output = reduce(&route, kind, &pis, &proof).unwrap();
            eprintln!(
                "synth{seed} {}: {} proof bytes, reduce (decode + verify + tx base output) {:.1} ms",
                name(kind),
                proof.len(),
                started.elapsed().as_secs_f64() * 1e3
            );
            assert_eq!(output, tx_base_output(kind, decode_fields(&pis).unwrap()).unwrap());
        }
    }
}

#[test]
fn real_negatives_are_refused() {
    let Some(dir) = fixtures() else {
        eprintln!("AZTEC_LEANVM_FIXTURES is not set: skipped");
        return;
    };
    let verifier = verifier(&dir);
    let route = LeanVmEpoch { verifier };
    let kind = TxKind::Private;
    let (pis, proof, plain) = fixture(&dir, 0, kind);
    let (other_pis, other_proof, _) = fixture(&dir, 1, kind);
    // A proof of other kernel public inputs, either way round.
    assert_eq!(reduce(&route, kind, &pis, &other_proof), Err(PROOF_REJECTED));
    assert_eq!(reduce(&route, kind, &other_pis, &proof), Err(PROOF_REJECTED));
    // A flipped public input field: its lowest bit.
    let mut flipped = pis.clone();
    flipped[32 * 100 + 31] ^= 1;
    assert_eq!(reduce(&route, kind, &flipped, &proof), Err(PROOF_REJECTED));
    // The other kind's bytecode, on the private kernel's statement.
    let statement = statement_digest(kind, &decode_fields(&pis).unwrap());
    assert!(route.verifier.verify(kind, &statement, &proof).is_ok());
    assert_eq!(route.verifier.verify(TxKind::Public, &statement, &proof), Err(PROOF_REJECTED));
    // A public proof given as a private-only one (also the other length).
    let (public_pis, public_proof, _) = fixture(&dir, 0, TxKind::Public);
    assert_eq!(reduce(&route, kind, &pis, &public_proof), Err(PROOF_REJECTED));
    assert!(reduce(&route, kind, &public_pis, &public_proof).is_err());
    // A truncated proof, and one with a byte more.
    assert_eq!(reduce(&route, kind, &pis, &proof[..proof.len() - 1]), Err(PROOF_DOES_NOT_DECODE));
    assert_eq!(reduce(&route, kind, &pis, &proof[..proof.len() / 2]), Err(PROOF_DOES_NOT_DECODE));
    let mut longer = proof.clone();
    longer.push(0);
    assert_eq!(reduce(&route, kind, &pis, &longer), Err(PROOF_DOES_NOT_DECODE));
    // A flipped proof byte in its stream.
    let mut tampered = proof.clone();
    tampered[100] ^= 1;
    assert_eq!(reduce(&route, kind, &pis, &tampered), Err(PROOF_REJECTED));
    // A non-canonical field: the field r - 1 + 1 written as r.
    let mut bad = pis.clone();
    bad[..32].copy_from_slice(&[
        0x30, 0x64, 0x4e, 0x72, 0xe1, 0x31, 0xa0, 0x29, 0xb8, 0x50, 0x45, 0xb6, 0x81, 0x81, 0x58,
        0x5d, 0x28, 0x33, 0xe8, 0x48, 0x79, 0xb9, 0x70, 0x91, 0x43, 0xe1, 0xf5, 0x93, 0xf0, 0x00,
        0x00, 0x01,
    ]);
    assert_eq!(
        reduce(&route, kind, &bad, &proof),
        Err(EpochError::Input("a kernel public input that is not canonical"))
    );
    // A plain proof, under the default policy (ZK client proofs only).
    assert_eq!(reduce(&route, kind, &pis, &plain), Err(PROOF_REJECTED));
}

/// With `accept-plain`, the same plain proof verifies, and a plain proof of other inputs does not.
#[cfg(feature = "accept-plain")]
#[test]
fn plain_proofs_verify_only_when_accepted() {
    let Some(dir) = fixtures() else {
        eprintln!("AZTEC_LEANVM_FIXTURES is not set: skipped");
        return;
    };
    let route = LeanVmEpoch { verifier: verifier(&dir).accepting_plain() };
    for kind in [TxKind::Private, TxKind::Public] {
        let (pis, _, plain) = fixture(&dir, 0, kind);
        let (other_pis, _, _) = fixture(&dir, 1, kind);
        let started = Instant::now();
        assert!(reduce(&route, kind, &pis, &plain).is_ok());
        eprintln!(
            "plain {}: verified in {:.1} ms",
            name(kind),
            started.elapsed().as_secs_f64() * 1e3
        );
        assert_eq!(reduce(&route, kind, &other_pis, &plain), Err(PROOF_REJECTED));
    }
}
