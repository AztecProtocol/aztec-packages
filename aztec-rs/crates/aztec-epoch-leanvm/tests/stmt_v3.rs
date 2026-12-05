//! TxStatement v3 (leanvm-bake `docs/vm-rev4/E-interface.md` §3b): the Rust codec and digest
//! against the reference vectors `e_vectors_v3.json` (from a leanvm-bake checkout beside this
//! aztec-packages checkout, or `AZTEC_E_VECTORS_V3`), every decode rule as a negative, and the map
//! from Turbo's kernel public inputs on the real epoch-72 (`AZTEC_EPOCH72_INPUT`): every kernel
//! maps, round-trips, and the epoch run on the v3 route mode gives the Chonk route's digest.

use std::path::{Path, PathBuf};

use aztec_crypto::Fr;
use aztec_epoch::kernel::TxKind;
use aztec_epoch_leanvm::stmt_v3::{
    self, CLASS_LOG, HEAD_BYTES, Item, K_EFF_G, K_LOG_BODY, K_TX_STATEMENT, L2L1_NR, LOG_NR,
    MapError, N_GROUPS, NH_NR, NH_RV, NULL_NR, PUB_NR, PUB_RV, Statement, TEARDOWN, V3Error,
    decode_v3, digest_v3, encode_v3, encode_v3_unchecked, from_kernel, magic_v3, to_kernel,
};

fn vectors() -> Option<serde_json::Value> {
    let path = std::env::var_os("AZTEC_E_VECTORS_V3").map(PathBuf::from).unwrap_or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../leanvm-bake/docs/vm-rev4/e_vectors_v3.json")
    });
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("{} not found: skipped", path.display());
        return None;
    };
    Some(serde_json::from_str(&text).unwrap())
}

fn h(v: &serde_json::Value) -> Vec<u8> {
    hex::decode(v.as_str().unwrap()).unwrap()
}

/// The keys are `BLAKE3("aztec-pq/v1/" || D)`.
#[test]
fn the_keys_are_the_pq1_keys() {
    let k = |d: &str| *blake3::hash(format!("aztec-pq/v1/{d}").as_bytes()).as_bytes();
    assert_eq!(K_TX_STATEMENT, k("TX_STATEMENT"));
    assert_eq!(K_LOG_BODY, k("LOG_BODY"));
    for (g, key) in K_EFF_G.iter().enumerate() {
        assert_eq!(*key, k(&format!("TX_EFFECTS_G{g}")));
    }
}

/// Both reference vectors: D, every chain, enc_groups, and decode/encode round trips.
#[test]
fn the_reference_vectors() {
    let Some(v) = vectors() else { return };
    for name in ["v3", "v3_pq1fr_items"] {
        let vec = &v[name];
        let st = h(&vec["statement"]);
        assert_eq!(st.len() as u64, vec["statement_bytes"].as_u64().unwrap());
        assert_eq!(&st[..HEAD_BYTES], &h(&vec["enc_head"])[..]);
        let d = digest_v3(&st).unwrap();
        assert_eq!(d.to_vec(), h(&vec["D"]), "{name}: D");
        let (chains, enc) = stmt_v3::chains_v3(&st).unwrap();
        assert_eq!(enc.to_vec(), h(&vec["enc_groups"]), "{name}: enc_groups");
        for (g, gv) in vec["groups"].as_array().unwrap().iter().enumerate() {
            assert_eq!(u64::from(chains[g].0), gv["n"].as_u64().unwrap(), "{name}: n_{g}");
            assert_eq!(chains[g].1.to_vec(), h(&gv["G"]), "{name}: G_{g}");
        }
        let s = decode_v3(&st).unwrap();
        assert_eq!(encode_v3(&s).unwrap(), st, "{name}: encode(decode) is the statement");
        // The structured items are the vector's.
        assert_eq!(s.groups[LOG_NR].len(), 1);
        let Item::Log(f) = &s.groups[LOG_NR][0] else { panic!() };
        assert_eq!(f.len(), vec["groups"][LOG_NR]["items"][0]["fields"].as_array().unwrap().len());
    }
}

fn sample() -> Option<(Statement, Vec<u8>)> {
    let v = vectors()?;
    let st = h(&v["v3"]["statement"]);
    Some((decode_v3(&st).unwrap(), st))
}

/// Every decode rule refuses (`e_ref.py` `selfcheck_v3`'s negatives and more), each at its rule.
#[test]
fn every_decode_rule_refuses() {
    let Some((s, st)) = sample() else { return };
    let refused = |what: &str, want: V3Error, mutate: &dyn Fn(&mut Statement)| {
        let mut m = s.clone();
        mutate(&mut m);
        let bytes = encode_v3_unchecked(&m);
        assert_eq!(digest_v3(&bytes), Err(want), "{what}: digest");
        assert_eq!(decode_v3(&bytes).err(), Some(want), "{what}: decode");
        assert_eq!(encode_v3(&m).err(), Some(want), "{what}: encode");
    };
    let zero = [0u8; 32];
    let mut r = [0u8; 32];
    r.copy_from_slice(&hex::decode("010000f093f5e1439170b97948e833285d588181b64550b829a031e1724e6430").unwrap());
    // Rule 2, the gap rule: a zero in the middle of every kind of list, and at the end.
    refused("zero nullifier in the middle", V3Error::ZeroItem(NULL_NR), &|m| m.groups[NULL_NR].insert(1, Item::Value(zero)));
    refused("zero note hash", V3Error::ZeroItem(NH_NR), &|m| m.groups[NH_NR].push(Item::Value(zero)));
    refused("zero revertible note hash first", V3Error::ZeroItem(NH_RV), &|m| m.groups[NH_RV].insert(0, Item::Value(zero)));
    refused("zero log tag", V3Error::ZeroItem(LOG_NR), &|m| {
        if let Item::Log(f) = &mut m.groups[LOG_NR][0] {
            f[0] = zero;
        }
    });
    refused("zero L2-to-L1 recipient", V3Error::ZeroItem(L2L1_NR), &|m| {
        if let Item::L2L1 { recipient, .. } = &mut m.groups[L2L1_NR][0] {
            *recipient = zero;
        }
    });
    refused("zero call", V3Error::ZeroItem(PUB_NR), &|m| {
        if let Item::Call { contract, .. } = &mut m.groups[PUB_NR][0] {
            *contract = zero;
        }
    });
    refused("zero teardown", V3Error::ZeroItem(TEARDOWN), &|m| {
        if let Item::Call { contract, .. } = &mut m.groups[TEARDOWN][0] {
            *contract = zero;
        }
    });
    refused("zero class log", V3Error::ZeroItem(CLASS_LOG), &|m| {
        if let Item::ClassLog { value, .. } = &mut m.groups[CLASS_LOG][0] {
            *value = zero;
        }
    });
    // Rule 2: a recipient of 160 bits or more.
    refused("recipient over 160 bits", V3Error::Recipient, &|m| {
        if let Item::L2L1 { recipient, .. } = &mut m.groups[L2L1_NR][0] {
            recipient[20] = 1;
        }
    });
    // Rule 3: no protocol nullifier.
    refused("no nullifier", V3Error::NoNullifier, &|m| m.groups[NULL_NR].clear());
    // Rule 4: counts over the caps, log length, fields >= r, integer ranges.
    refused("65 note hashes", V3Error::TooManyItems(NH_NR), &|m| {
        m.groups[NH_NR] = (1..=65u8).map(|i| Item::Value([i; 32].map(|b| b & 0x0f))).collect()
    });
    refused("9 L2-to-L1 messages", V3Error::TooManyItems(L2L1_NR), &|m| {
        let x = m.groups[L2L1_NR][0].clone();
        m.groups[L2L1_NR] = vec![x; 9];
    });
    refused("33 calls", V3Error::TooManyItems(PUB_RV), &|m| {
        let x = m.groups[PUB_RV][0].clone();
        m.groups[PUB_RV] = vec![x; 33];
    });
    refused("two teardown requests", V3Error::TooManyItems(TEARDOWN), &|m| {
        let x = m.groups[TEARDOWN][0].clone();
        m.groups[TEARDOWN].push(x);
    });
    refused("two class logs", V3Error::TooManyItems(CLASS_LOG), &|m| {
        let x = m.groups[CLASS_LOG][0].clone();
        m.groups[CLASS_LOG].push(x);
    });
    refused("log over 16 fields", V3Error::LogLength, &|m| {
        if let Item::Log(f) = &mut m.groups[LOG_NR][0] {
            f.extend([[1u8; 32].map(|b| b & 1); 12]);
        }
    });
    refused("empty log", V3Error::LogLength, &|m| m.groups[LOG_NR][0] = Item::Log(vec![]));
    refused("a nullifier x + r", V3Error::NonCanonical, &|m| m.groups[NULL_NR][1] = Item::Value(r));
    refused("a header field = r", V3Error::NonCanonical, &|m| m.head.header[7] = r);
    refused("fee payer = r", V3Error::NonCanonical, &|m| m.head.fee_payer = r);
    refused("a log field = r", V3Error::NonCanonical, &|m| {
        if let Item::Log(f) = &mut m.groups[LOG_NR][0] {
            f[2] = r;
        }
    });
    refused("calldata hash = r", V3Error::NonCanonical, &|m| {
        if let Item::Call { calldata_hash, .. } = &mut m.groups[PUB_NR][0] {
            *calldata_hash = r;
        }
    });
    // Rule 5: expiration 0.
    refused("expiration 0", V3Error::Expiration, &|m| m.head.expiration_timestamp = 0);
    // Rule 1: the shape.
    refused("shape 0 with public calls", V3Error::Shape, &|m| m.head.shape = 0);
    refused("shape 1 without calls", V3Error::Shape, &|m| {
        for g in [PUB_NR, PUB_RV, TEARDOWN] {
            m.groups[g].clear();
        }
    });
    refused("private with a revertible note hash", V3Error::RevertibleInPrivate, &|m| {
        m.head.shape = 0;
        for g in [PUB_NR, PUB_RV, TEARDOWN] {
            m.groups[g].clear();
        }
    });

    // Byte-level: range cells, magic, trailing, truncated, v2's magic.
    let cell_at = |at: usize, x: u128| {
        let mut b = st.clone();
        b[at..at + 16].copy_from_slice(&x.to_le_bytes());
        b
    };
    let gas_limits_da = 16 + 32 * 27;
    assert_eq!(digest_v3(&cell_at(gas_limits_da, 1 << 32)), Err(V3Error::Range), "u32 range");
    let expiration = HEAD_BYTES - 16;
    assert_eq!(digest_v3(&cell_at(expiration, 1 << 64)), Err(V3Error::Range), "u64 range");
    assert_eq!(digest_v3(&cell_at(0, magic_v3(2))), Err(V3Error::Magic), "shape 2");
    assert_eq!(digest_v3(&cell_at(0, magic_v3(1) | 1 << 64)), Err(V3Error::Magic), "magic's high bytes");
    let v2_magic = u32::from_le_bytes(*b"AZPQ") as u128 | 2 << 32 | 1 << 48;
    assert_eq!(digest_v3(&cell_at(0, v2_magic)), Err(V3Error::Magic), "v2's magic is never v3");
    let mut trailing = st.clone();
    trailing.push(0);
    assert_eq!(digest_v3(&trailing), Err(V3Error::Trailing));
    assert_eq!(digest_v3(&st[..st.len() - 1]), Err(V3Error::Truncated));
    assert_eq!(digest_v3(&st[..HEAD_BYTES - 1]), Err(V3Error::Truncated));
    // is_static 2: the first PUB_NR call's is_static cell.
    let is_static = {
        let mut m = s.clone();
        m.groups[PUB_NR].clear();
        // The offset of PUB_NR's first item: everything before it, then its count cell.
        encode_v3_unchecked(&m).len() - stmt_tail_len(&m) + 16 + 64
    };
    assert_eq!(digest_v3(&cell_at(is_static, 2)), Err(V3Error::Range), "is_static 2");
    // A count cell past its cap without the items (a forged count allocates nothing).
    let nh_count = HEAD_BYTES;
    assert_eq!(digest_v3(&cell_at(nh_count, u128::MAX)), Err(V3Error::TooManyItems(NH_NR)));

    // Each item, and the order, are bound in D.
    let d0 = digest_v3(&st).unwrap();
    let mut m = s.clone();
    if let Item::Log(f) = &mut m.groups[LOG_NR][0] {
        f[3][0] ^= 1;
    }
    assert_ne!(digest_v3(&encode_v3(&m).unwrap()).unwrap(), d0, "a log body field is bound");
    let mut m = s.clone();
    m.groups[NULL_NR].swap(0, 1);
    assert_ne!(digest_v3(&encode_v3(&m).unwrap()).unwrap(), d0, "the order is bound");
    let mut m = s.clone();
    m.head.header[24][0] ^= 1;
    assert_ne!(digest_v3(&encode_v3(&m).unwrap()).unwrap(), d0, "the header is bound");
}

/// The bytes of groups PUB_NR.. of a statement (to find PUB_NR's offset).
fn stmt_tail_len(m: &Statement) -> usize {
    let mut only = m.clone();
    for g in 0..PUB_NR {
        only.groups[g].clear();
    }
    encode_v3_unchecked(&only).len() - HEAD_BYTES - 16 * PUB_NR
}

// ---- Turbo's kernels ----

use aztec_epoch::input::{Frame, FrameReader, Input};
use aztec_epoch::{EpochError, Route};
use aztec_epoch_chonk::ChonkEpoch;
use aztec_epoch_leanvm::agg::{
    AGGREGATE_REJECTED, LeanVmAggEpochV3, MockAggregateVerifier, TxStatement,
};
use leanvm_epoch_input_builder::{KernelTx, kernel_public_inputs, read_frames, transcode_frames};

fn epoch72() -> Option<(Input, Vec<KernelTx>)> {
    let Some(path) = std::env::var_os("AZTEC_EPOCH72_INPUT") else {
        eprintln!("AZTEC_EPOCH72_INPUT is not set: skipped");
        return None;
    };
    let input = Input::from_frames(&read_frames(Path::new(&path)).unwrap(), ChonkEpoch::TX_FRAMES).unwrap();
    let kernels = kernel_public_inputs(&input).unwrap();
    Some((input, kernels))
}

const EXT: stmt_v3::HeaderExt = [[0u8; 32]; 2];

/// Every epoch-72 kernel maps to a v3 statement and back, field for field.
#[test]
fn every_epoch72_kernel_maps_and_round_trips() {
    let Some((_, kernels)) = epoch72() else { return };
    let vk_tree_root = kernels[0].public_inputs[33];
    let (mut private, mut public, mut bytes) = (0, 0, [0usize; 2]);
    for (i, tx) in kernels.iter().enumerate() {
        assert_eq!(tx.public_inputs[33], vk_tree_root, "one vk_tree_root");
        let s = from_kernel(tx.kind, &tx.public_inputs, &EXT).unwrap_or_else(|e| panic!("tx {i}: {e:?}"));
        let wire = encode_v3(&s).unwrap_or_else(|e| panic!("tx {i}: {e:?}"));
        let (k, d) = stmt_v3::reduce_v3(tx.kind, &wire, vk_tree_root).unwrap();
        assert_eq!(k, tx.public_inputs, "tx {i}: the kernel round-trips");
        assert_eq!(d, digest_v3(&wire).unwrap());
        assert_eq!(to_kernel(tx.kind, &s, vk_tree_root).unwrap().1, EXT);
        let other = match tx.kind {
            TxKind::Private => TxKind::Public,
            TxKind::Public => TxKind::Private,
        };
        assert_eq!(stmt_v3::reduce_v3(other, &wire, vk_tree_root).err(), Some(MapError::Kind));
        match tx.kind {
            TxKind::Private => private += 1,
            TxKind::Public => public += 1,
        }
        bytes[usize::from(tx.kind == TxKind::Public)] += wire.len();
    }
    eprintln!(
        "epoch-72: {private} private-only, {public} public kernels map; mean v3 statement {} / {} B",
        bytes[0] / private.max(1),
        bytes[1] / public.max(1)
    );
}

/// The kernels v3 cannot say are refused by the map, each at its reason.
#[test]
fn the_map_refuses_what_v3_cannot_say() {
    let Some((_, kernels)) = epoch72() else { return };
    let private = kernels.iter().find(|t| t.kind == TxKind::Private).unwrap();
    let public = kernels.iter().find(|t| t.kind == TxKind::Public).unwrap();
    let pk = &private.public_inputs;
    // A gap: the first nullifier zeroed while the second is set (offset 35 + 64).
    let mut k = pk.clone();
    assert!(!k[35 + 64 + 1].is_zero(), "tx has two nullifiers");
    k[35 + 64] = Fr::ZERO;
    assert_eq!(from_kernel(TxKind::Private, &k, &EXT).err(), Some(MapError::Gap(35 + 64 + 1)), "reported at the nonzero slot after the gap");
    // A gas limit over u32, an expiration over u64.
    let mut k = pk.clone();
    k[25] = Fr::from_u128(1 << 32);
    assert_eq!(from_kernel(TxKind::Private, &k, &EXT).err(), Some(MapError::Range(25)));
    let mut k = pk.clone();
    let last = k.len() - 1;
    k[last] = Fr::from_u128(1 << 64);
    assert_eq!(from_kernel(TxKind::Private, &k, &EXT).err(), Some(MapError::Range(last)));
    // The wrong length.
    assert_eq!(from_kernel(TxKind::Public, pk, &EXT).err(), Some(MapError::Length));
    // A public kernel with a class log (offset 35 + the class log slot of the non-revertible half).
    let mut k = public.public_inputs.clone();
    let class = 35 + 128 + 24 + 64 * 17;
    k[class] = Fr::from_u64(7);
    k[class + 1] = Fr::from_u64(1);
    assert_eq!(from_kernel(TxKind::Public, &k, &EXT).err(), Some(MapError::PublicClassLog));
    // A public kernel without calls.
    let mut k = public.public_inputs.clone();
    let calls_nr = 35 + 128 + 24 + 64 * 17 + 3;
    let data = calls_nr - 35 + 32 * 4;
    for o in [calls_nr, calls_nr + data, 35 + 2 * data] {
        for f in &mut k[o..o + if o == 35 + 2 * data { 4 } else { 128 }] {
            *f = Fr::ZERO;
        }
    }
    assert_eq!(from_kernel(TxKind::Public, &k, &EXT).err(), Some(MapError::PublicWithoutCall));
}

fn mock_epoch(input: &Input, kernels: &[KernelTx], tamper: impl Fn(usize, &mut Vec<u8>)) -> Result<[u8; 32], EpochError> {
    let vk_tree_root = kernels[0].public_inputs[33];
    let mut statements = Vec::new();
    let mut wires = Vec::new();
    for (i, tx) in kernels.iter().enumerate() {
        let wire = encode_v3(&from_kernel(tx.kind, &tx.public_inputs, &EXT).unwrap()).unwrap();
        statements.push(TxStatement { kind: u8::from(tx.kind == TxKind::Public), digest: digest_v3(&wire).unwrap() });
        let mut w = wire;
        tamper(i, &mut w);
        wires.push(w);
    }
    let agg = MockAggregateVerifier::prove(&statements);
    let input = transcode_frames(input, kernels, |i, _| Ok(vec![Frame::Bytes(wires[i].clone())]), vec![Frame::Bytes(agg)]).unwrap();
    let frames = input.to_frames()?;
    let route = LeanVmAggEpochV3 { verifier: MockAggregateVerifier, vk_tree_root };
    aztec_epoch::run_frames(&mut FrameReader::new(&frames), &route, &aztec_chonk::host::ArkworksPairing::new(), &aztec_crypto::advice::InPlace)
}

/// The epoch run on the v3 route mode (each transaction a v3 wire statement, the aggregate a mock
/// over the v3 `D`s) commits the Chonk route's digest; a statement byte changed is refused.
#[test]
fn epoch72_on_the_v3_route_gives_the_chonk_digest() {
    let Some((input, kernels)) = epoch72() else { return };
    let expected: [u8; 32] = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/epoch-72/input.out"))
        .unwrap()
        .try_into()
        .unwrap();
    let t = std::time::Instant::now();
    assert_eq!(mock_epoch(&input, &kernels, |_, _| {}), Ok(expected));
    eprintln!("epoch-72 on the v3 route (mock aggregate): {:.2} s", t.elapsed().as_secs_f64());
    // The header's extra fields are bound in D but not in the kernel: changed, D changes.
    let r = mock_epoch(&input, &kernels, |i, w| {
        if i == 5 {
            w[16 + 32 * 23] ^= 1;
        }
    });
    assert_eq!(r, Err(AGGREGATE_REJECTED));
    // A trailing byte: the statement is refused.
    let r = mock_epoch(&input, &kernels, |i, w| {
        if i == 7 {
            w.push(0);
        }
    });
    assert!(matches!(r, Err(EpochError::Input(_))), "{r:?}");
}

#[allow(dead_code)]
fn _unused() -> usize {
    N_GROUPS
}
