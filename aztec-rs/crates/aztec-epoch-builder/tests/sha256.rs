//! The host's `sha2` SHA-256 against the guest's portable implementation, on which the digests in
//! the epoch's fixtures were computed.

use std::path::Path;
use std::time::{Duration, Instant};

use aztec_crypto::sha256::sha256;
use aztec_epoch_builder::inputs::{Record, read_records};
use sha2::{Digest, Sha256};

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i.wrapping_mul(31) ^ (i >> 7)) as u8).collect()
}

#[test]
fn sha2_and_the_guests_sha256_agree() {
    for len in [0, 1, 55, 56, 63, 64, 65, 1000, (1 << 20) + 3] {
        let message = pattern(len);
        let host: [u8; 32] = Sha256::digest(&message).into();
        assert_eq!(host, sha256(&message), "a message of {len} bytes");
    }
}

#[test]
fn sha2_hashes_a_message_in_pieces_as_in_one() {
    let message = pattern(5000);
    let mut hash = Sha256::new();
    for piece in message.chunks(777) {
        hash.update(piece);
    }
    let pieces: [u8; 32] = hash.finalize().into();
    assert_eq!(pieces, sha256(&message));
}

fn fastest(runs: usize, mut work: impl FnMut()) -> Duration {
    (0..runs)
        .map(|_| {
            let started = Instant::now();
            work();
            started.elapsed()
        })
        .min()
        .expect("a run")
}

#[test]
#[ignore = "a measurement: taskset -c 16 cargo test --release -p aztec-epoch-builder --test sha256 -- --ignored --nocapture"]
fn hashing_the_input_file_and_the_proofs() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/epoch-72-sha256");
    let Ok(input) = std::fs::read(dir.join("input.bin")) else {
        eprintln!("{} is not there: skipping", dir.display());
        return;
    };
    let mb = input.len() as f64 / 1e6;
    let portable = fastest(3, || {
        std::hint::black_box(sha256(&input));
    });
    let host = fastest(3, || {
        std::hint::black_box(Sha256::digest(&input));
    });
    eprintln!(
        "input.bin, {mb:.1} MB: portable {:.1} MB/s, sha2 {:.1} MB/s",
        mb / portable.as_secs_f64(),
        mb / host.as_secs_f64()
    );

    let records = read_records(&dir.join("run.bin")).expect("reads the request log");
    let proofs: Vec<&[u8]> = records
        .iter()
        .filter_map(|r| match r {
            Record::Block(b) => Some(b.txs.iter().map(|tx| tx.proof.as_slice())),
            _ => None,
        })
        .flatten()
        .collect();
    let portable = fastest(3, || {
        for proof in &proofs {
            std::hint::black_box(sha256(proof));
        }
    });
    let host = fastest(3, || {
        for proof in &proofs {
            std::hint::black_box(Sha256::digest(proof));
        }
    });
    let per_proof = |d: Duration| d.as_secs_f64() * 1e3 / proofs.len() as f64;
    eprintln!(
        "{} proofs: portable {:.3} ms each, sha2 {:.3} ms each",
        proofs.len(),
        per_proof(portable),
        per_proof(host)
    );
}
