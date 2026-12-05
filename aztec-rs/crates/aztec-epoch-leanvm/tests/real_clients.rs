//! The aggregate route over REAL client proofs ([`LeanVmAggEpochV1a`]). The clients are gen.py's
//! pq1-fr transfers (configs a, b, c, d), the programs `PXE.proveTx` proves and a strict node
//! accepts. Each tx carries its TxStatement v1a, and the epoch carries one leanVM aggregate of the
//! four client proofs, made by leanvm-bake `aztec_turbo/real/run_real.sh` and checked with its key
//! v3.
//!
//! This is a route-level test. Each transaction is reduced, then `finish` is called once. There is
//! no Turbo world state for these transactions, so no whole epoch is run. The test checks:
//! - that each reduced kernel says what the statement says;
//! - that `D` is the node's `D`;
//! - that the aggregate verifies;
//! - that every tamper is refused.
//!
//! Variables: `AZTEC_LEANVM_REAL_DIR` (gen_real_clients.py's output: `turbo_txs.json`),
//! `AZTEC_LEANVM_REAL_AGG` (the aggregate's `.proof`), `AZTEC_LEANVM_REAL_KEY` (the key v3
//! directory). Without them the test says so and passes.

use std::path::PathBuf;

use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::Fr;
use aztec_crypto::advice::InPlace;
use aztec_epoch::kernel::{TxKind, compute_tx_hash};
use aztec_epoch::{EpochError, Route};
use aztec_epoch_leanvm::agg::{
    AGGREGATE_DOES_NOT_DECODE, AGGREGATE_REJECTED, LeanVmAggEpochV1a, LeanVmAggVerifier,
    STATEMENT_V1A_REFUSED, TxStatement, UNKNOWN_CLIENT_PROGRAM,
};
use aztec_epoch_leanvm::encode_field_words;
use aztec_epoch_leanvm::stmt_v1a::{self, V1aError, decode_v1a, digest_v1a};

struct Tx {
    program: u8,
    statement: Vec<u8>,
    d: [u8; 32],
    header: Vec<Fr>,
}

fn fr_hex(s: &str) -> Fr {
    let h = s.trim_start_matches("0x");
    let b = hex::decode(format!("{h:0>64}")).unwrap();
    Fr::from_be_bytes_canonical(&b.try_into().unwrap()).unwrap()
}

fn fr_le(b: &[u8; 32]) -> Fr {
    let mut be = *b;
    be.reverse();
    Fr::from_be_bytes_canonical(&be).unwrap()
}

/// A Turbo anchor header whose fields 0, 4, 6, 8 and 16 (the timestamp) are the five the client's
/// anchor hash opens. Every other field is arbitrary: no client proof binds them, and in Turbo the
/// tx base's archive membership of the header's hash binds them.
fn header(anchor: &[Fr; 5], salt: u64) -> Vec<Fr> {
    let mut h: Vec<Fr> = (0..23u64).map(|i| Fr::from_u64(1000 * salt + i + 1)).collect();
    for (at, f) in stmt_v1a::ANCHOR_FIELDS.into_iter().zip(anchor) {
        h[at] = *f;
    }
    h
}

fn load() -> Option<(Vec<Tx>, Vec<u8>, LeanVmAggVerifier)> {
    let vars = ["AZTEC_LEANVM_REAL_DIR", "AZTEC_LEANVM_REAL_AGG", "AZTEC_LEANVM_REAL_KEY"];
    let Some([dir, agg, key]) = vars
        .iter()
        .map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect::<Option<Vec<_>>>()
        .map(|v| <[PathBuf; 3]>::try_from(v).unwrap())
    else {
        eprintln!("{vars:?} are not all set: skipped");
        return None;
    };
    let j: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("turbo_txs.json")).unwrap()).unwrap();
    let txs = j
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let anchor: Vec<Fr> = t["anchor"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| fr_hex(x.as_str().unwrap()))
                .collect();
            Tx {
                program: t["program"].as_u64().unwrap() as u8,
                statement: hex::decode(t["statement"].as_str().unwrap()).unwrap(),
                d: hex::decode(t["D"].as_str().unwrap()).unwrap().try_into().unwrap(),
                header: header(&anchor.try_into().unwrap(), i as u64),
            }
        })
        .collect();
    let verifier = LeanVmAggVerifier::from_dir_any(&key).expect("the key v3 loads");
    Some((txs, std::fs::read(agg).unwrap(), verifier))
}

fn frame(t: &Tx) -> (Vec<u8>, Vec<u64>) {
    let mut b = vec![t.program];
    b.extend(&t.statement);
    (b, encode_field_words(&t.header))
}

fn reduce(
    route: &LeanVmAggEpochV1a<&LeanVmAggVerifier>,
    f: &(Vec<u8>, Vec<u64>),
    kind: TxKind,
) -> Result<(Vec<Fr>, TxStatement), EpochError> {
    route.reduce(&(f.0.as_slice(), f.1.as_slice()), kind, &InPlace)
}

fn epoch(
    route: &LeanVmAggEpochV1a<&LeanVmAggVerifier>,
    frames: &[(Vec<u8>, Vec<u64>)],
    agg: &[u8],
) -> Result<(), EpochError> {
    let reduced = frames
        .iter()
        .map(|f| reduce(route, f, TxKind::Private).map(|r| r.1))
        .collect::<Result<Vec<_>, _>>()?;
    route.finish(reduced, &agg, &ArkworksPairing::new(), &InPlace)
}

// Turbo's private kernel layout (aztec_epoch::kernel).
const CONSTANTS: usize = 35;
const NULLIFIERS: usize = CONSTANTS + 64;
const LOGS: usize = CONSTANTS + 128 + 24;
const TAIL: usize = CONSTANTS + 128 + 24 + 64 * 17 + 3;

#[test]
fn real_client_proofs_through_the_v1a_aggregate_route() {
    let Some((txs, agg, verifier)) = load() else { return };
    let s0 = decode_v1a(&txs[0].statement).unwrap();
    let vk_tree_root = fr_le(&s0.kernel_id);
    let route = LeanVmAggEpochV1a { verifier: &verifier, vk_tree_root };
    let frames: Vec<_> = txs.iter().map(frame).collect();

    // Each transaction: D is the node's, and the kernel says what the statement says.
    for (t, f) in txs.iter().zip(&frames) {
        let s = decode_v1a(&t.statement).unwrap();
        assert_eq!(digest_v1a(&t.statement).unwrap(), t.d, "D is node_verifier's");
        let (out, r) = reduce(&route, f, TxKind::Private).unwrap();
        assert_eq!(r, TxStatement { kind: t.program, digest: t.d });
        let n = TxKind::Private.kernel_length();
        assert_eq!(out.len(), n + 2);
        let k = &out[..n];
        assert_eq!(&k[..23], &t.header[..]);
        assert_eq!(k[23], fr_le(&s.chain_id));
        assert_eq!(k[24], fr_le(&s.version));
        assert_eq!(k[26], Fr::from_u64(s.gas_limits[1].into()));
        assert_eq!(k[30], Fr::from_u128(s.max_fees_per_gas[1]));
        assert_eq!(k[33], vk_tree_root);
        assert_eq!(k[34], fr_le(&s.protocol_contracts_hash));
        for (i, v) in s.note_hashes.iter().enumerate() {
            assert_eq!(k[CONSTANTS + i], fr_le(v));
        }
        assert!(k[CONSTANTS + s.note_hashes.len()].is_zero());
        for (i, v) in s.nullifiers.iter().enumerate() {
            assert_eq!(k[NULLIFIERS + i], fr_le(v));
        }
        assert!(k[NULLIFIERS + s.nullifiers.len()].is_zero());
        for (i, l) in s.logs.iter().enumerate() {
            for (j, x) in l.iter().enumerate() {
                assert_eq!(k[LOGS + 17 * i + j], fr_le(x));
            }
            assert_eq!(k[LOGS + 17 * i + 16], Fr::from_u64(l.len() as u64));
        }
        assert_eq!(k[TAIL + 1], Fr::from_u64(s.gas_used[1].into()));
        assert_eq!(k[TAIL + 2], fr_le(&s.fee_payer));
        // The real expiration: the anchor's timestamp (header field 16) + MAX_TX_LIFETIME.
        let anchor_ts = t.header[stmt_v1a::HEADER_TIMESTAMP].to_u64().unwrap();
        assert_eq!(s.expiration_timestamp, anchor_ts + stmt_v1a::MAX_TX_LIFETIME);
        assert_eq!(k[TAIL + 3], Fr::from_u64(s.expiration_timestamp));
        assert_eq!(out[n], compute_tx_hash(TxKind::Private, k).unwrap());
        eprintln!(
            "tx program {}: {} note hashes, {} nullifiers, {} logs, anchor ts {anchor_ts}, \
             expiration {}, D {}",
            t.program,
            s.note_hashes.len(),
            s.nullifiers.len(),
            s.logs.len(),
            s.expiration_timestamp,
            hex::encode(t.d)
        );
    }

    // The epoch: the real aggregate verifies.
    assert_eq!(epoch(&route, &frames, &agg), Ok(()));

    // Refused: the order, a drop, a duplicate, another program named.
    let mut swapped = frames.clone();
    swapped.swap(1, 2);
    assert_eq!(epoch(&route, &swapped, &agg), Err(AGGREGATE_REJECTED));
    assert_eq!(epoch(&route, &frames[..3], &agg), Err(AGGREGATE_REJECTED));
    let mut dup = frames.clone();
    dup.push(frames[0].clone());
    assert_eq!(epoch(&route, &dup, &agg), Err(AGGREGATE_REJECTED));
    let mut other = frames.clone();
    other[0].0[0] = 1;
    assert_eq!(epoch(&route, &other, &agg), Err(AGGREGATE_REJECTED));
    let mut unknown = frames.clone();
    unknown[0].0[0] = 4;
    assert_eq!(epoch(&route, &unknown, &agg), Err(UNKNOWN_CLIENT_PROGRAM));

    // Refused: a changed statement. A note hash's low byte gives another D, which the aggregate
    // does not prove; a gas-used byte too.
    let nh_at = 1 + stmt_v1a::HEAD_BYTES + 16;
    let mut changed = frames.clone();
    changed[1].0[nh_at] ^= 1;
    assert_eq!(epoch(&route, &changed, &agg), Err(AGGREGATE_REJECTED));
    let gas_at = 1 + 20 * 16;
    let mut gas = frames.clone();
    gas[2].0[gas_at] ^= 1;
    assert_eq!(epoch(&route, &gas, &agg), Err(AGGREGATE_REJECTED));

    // Refused at decode: trailing bytes, truncation, a non-canonical field, the magic, a nonzero
    // L2-to-L1 count, a public transaction.
    for (what, f, e) in [
        (
            "trailing",
            {
                let mut f = frames[0].clone();
                f.0.extend([0u8; 16]);
                f
            },
            V1aError::Trailing,
        ),
        (
            "truncated",
            {
                let mut f = frames[0].clone();
                f.0.truncate(f.0.len() - 16);
                f
            },
            V1aError::Truncated,
        ),
        (
            "non-canonical",
            {
                let mut f = frames[0].clone();
                f.0[nh_at..nh_at + 32].fill(0xff);
                f
            },
            V1aError::NonCanonical,
        ),
        (
            "magic",
            {
                let mut f = frames[0].clone();
                f.0[1] ^= 1;
                f
            },
            V1aError::Magic,
        ),
    ] {
        assert_eq!(decode_v1a(&f.0[1..]).err(), Some(e), "{what}");
        assert_eq!(
            reduce(&route, &f, TxKind::Private).err(),
            Some(STATEMENT_V1A_REFUSED),
            "{what}"
        );
    }
    assert_eq!(reduce(&route, &frames[0], TxKind::Public).err(), Some(STATEMENT_V1A_REFUSED));

    // Refused: an anchor header that does not open the anchor hash (each bound field), or whose
    // public data root is not the head's; a vk_tree_root other than the kernel id.
    for at in stmt_v1a::ANCHOR_FIELDS {
        let mut f = txs[0].clone_frame();
        f.1 = {
            let mut h = txs[0].header.clone();
            h[at] += Fr::ONE;
            encode_field_words(&h)
        };
        assert_eq!(
            reduce(&route, &f, TxKind::Private).err(),
            Some(STATEMENT_V1A_REFUSED),
            "header {at}"
        );
    }
    let wrong_vk = LeanVmAggEpochV1a { verifier: &verifier, vk_tree_root: vk_tree_root + Fr::ONE };
    assert_eq!(reduce(&wrong_vk, &frames[0], TxKind::Private).err(), Some(STATEMENT_V1A_REFUSED));
    // An unbound header field changes the kernel (and its tx hash) but not D.
    let mut f = txs[0].clone_frame();
    let mut h = txs[0].header.clone();
    h[14] += Fr::ONE;
    f.1 = encode_field_words(&h);
    let (o1, r1) = reduce(&route, &f, TxKind::Private).unwrap();
    let (o0, r0) = reduce(&route, &frames[0], TxKind::Private).unwrap();
    assert_eq!(r0, r1);
    assert_ne!(o0, o1);

    // The route's own expiration rule (the client proves it too, so only a statement no client
    // proof backs reaches it): a statement whose anchor hash opens a header with an earlier
    // timestamp, so that expiration > anchor ts + MAX_TX_LIFETIME, or with expiration 0, is
    // refused at reduce, before D.
    let exp_at = 1 + 23 * stmt_v1a::CELL;
    let s0 = decode_v1a(&txs[0].statement).unwrap();
    for (what, ts, exp) in [
        (
            "over the lifetime",
            s0.expiration_timestamp - stmt_v1a::MAX_TX_LIFETIME - 1,
            s0.expiration_timestamp,
        ),
        ("zero", s0.expiration_timestamp - stmt_v1a::MAX_TX_LIFETIME, 0),
    ] {
        let mut h = txs[0].header.clone();
        h[stmt_v1a::HEADER_TIMESTAMP] = Fr::from_u64(ts);
        let mut f = (frames[0].0.clone(), encode_field_words(&h));
        f.0[1 + 16..1 + 48].copy_from_slice(&stmt_v1a::anchor_hash(&h));
        f.0[exp_at..exp_at + 16].copy_from_slice(&u128::from(exp).to_le_bytes());
        let s = decode_v1a(&f.0[1..]).unwrap();
        assert_eq!(
            stmt_v1a::to_kernel(&s, &h, vk_tree_root).err(),
            Some(V1aError::Expiration),
            "{what}"
        );
        assert_eq!(
            reduce(&route, &f, TxKind::Private).err(),
            Some(STATEMENT_V1A_REFUSED),
            "{what}"
        );
        // At exactly anchor ts + MAX_TX_LIFETIME the route admits it (the aggregate decides D).
        if exp != 0 {
            h[stmt_v1a::HEADER_TIMESTAMP] = Fr::from_u64(ts + 1);
            f.0[1 + 16..1 + 48].copy_from_slice(&stmt_v1a::anchor_hash(&h));
            assert!(stmt_v1a::to_kernel(&decode_v1a(&f.0[1..]).unwrap(), &h, vk_tree_root).is_ok());
        }
    }

    // Refused: the aggregate's bytes.
    let mut flip = agg.clone();
    let mid = flip.len() / 2;
    flip[mid] ^= 1;
    assert_eq!(epoch(&route, &frames, &flip), Err(AGGREGATE_REJECTED));
    assert_eq!(epoch(&route, &frames, &agg[..agg.len() - 1]).is_err(), true);
    assert_eq!(epoch(&route, &frames, &[]), Err(AGGREGATE_DOES_NOT_DECODE));
}

impl Tx {
    fn clone_frame(&self) -> (Vec<u8>, Vec<u64>) {
        frame(self)
    }
}
