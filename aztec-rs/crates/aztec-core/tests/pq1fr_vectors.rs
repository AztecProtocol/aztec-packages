//! pq1-fr against the reference vectors (`tests/data/pq1fr_vectors.json`, a copy of
//! `aztec_state/pq1fr/vectors.json`, which `pq1fr.py --json` regenerates): every domain's key and
//! sample, the four trees' empty subtrees and roots, the indexed trees' genesis, a note hash path,
//! the siloing chain and a contract class id and address derivation.
#![cfg(feature = "pq1fr")]

use aztec_core::Fr;
use aztec_core::constants::{FEE_JUICE_BALANCES_SLOT, UPDATED_CLASS_IDS_SLOT};
use aztec_core::crypto::advice::InPlace;
use aztec_core::crypto::keccakf1600;
use aztec_core::hashing::{
    compute_contract_address, compute_contract_class_id, compute_leaf_slot,
    compute_private_functions_root, compute_public_keys_hash, contract_update_slot,
    fee_juice_balance_slot, make_unique_note_hash, silo_note_hash, silo_nullifier,
};
use aztec_core::pq1fr::{self, Domain, INDEXED_TAIL_NEXT};
use aztec_core::trees::{
    EagerTree, Flavour, IndexedTree, KeyedLeaf, L1_TO_L2, Leaf, NOTE_HASH, NULLIFIER,
    NullifierLeaf, PUBLIC_DATA, PartialTree, PublicDataLeaf, Recording, TAIL_NEXT_KEY,
    WitnessReplay,
};
use aztec_core::types::{
    ContractInstance, IndexedLeaf, MerkleTreeId, NullifierLeafValue, PublicDataLeafValue,
    PublicKeys,
};
use serde_json::Value;

/// Domains defined by addenda that `vectors.json` does not hold yet, each with its own vector test.
const ADDENDUM_DOMAINS: [Domain; 0] = [];

/// Client-side domains the reference defines that Turbo's epoch program never computes (ACIR public
/// inputs, the app hash, the app outgoing and tagging secret keys), so `Domain` leaves them out.
const REFERENCE_ONLY: [&str; 4] = ["ACIR_PUBLIC", "APP_HASH", "OVSK_APP", "TSK_APP"];

fn vectors() -> Value {
    serde_json::from_str(include_str!("data/pq1fr_vectors.json")).expect("parses the vectors")
}

/// A big-endian hex integer below the modulus.
fn fr(v: &Value) -> Fr {
    let digits = v.as_str().expect("a hex string").trim_start_matches("0x");
    let padded = format!("{digits:0>64}");
    let mut bytes = [0u8; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).expect("hex");
    }
    Fr::from_be_bytes_canonical(&bytes).expect("below the modulus")
}

fn bytes32(hex: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

fn domain(name: &str) -> Domain {
    Domain::ALL.into_iter().find(|d| d.name() == name).unwrap_or_else(|| panic!("domain {name}"))
}

fn flavour(tree: &str) -> (Flavour, MerkleTreeId) {
    match tree {
        "NOTE_HASH" => (NOTE_HASH, MerkleTreeId::NoteHashTree),
        "NULLIFIER" => (NULLIFIER, MerkleTreeId::NullifierTree),
        "PUBLIC_DATA" => (PUBLIC_DATA, MerkleTreeId::PublicDataTree),
        "L1_TO_L2" => (L1_TO_L2, MerkleTreeId::L1ToL2MessageTree),
        // Rev 2's validated-class tree (PLAN R4) is not one of Turbo's trees: a flavour over its
        // node domain, with its empty subtrees computed here (the tree id only labels the tree).
        "VALIDATED_CLASS" => {
            let mut zeros = vec![Fr::ZERO];
            for _ in 0..20 {
                let z = *zeros.last().unwrap();
                zeros.push(pq1fr::hash2(Domain::ValidatedClassNode, &z, &z));
            }
            let zeros: &'static [Fr] = Box::leak(zeros.into_boxed_slice());
            let flavour =
                Flavour { separator: Fr::ZERO, zeros, pq1fr: Some(Domain::ValidatedClassNode) };
            (flavour, MerkleTreeId::Archive)
        }
        _ => panic!("tree {tree}"),
    }
}

/// SHA3-256 (FIPS 202), for the incoming viewing key hash of an ML-KEM key.
fn sha3_256(data: &[u8]) -> [u8; 32] {
    const RATE: usize = 136;
    let mut state = [0u64; 25];
    let mut padded = data.to_vec();
    padded.push(0x06);
    while padded.len() % RATE != 0 {
        padded.push(0);
    }
    *padded.last_mut().unwrap() |= 0x80;
    for block in padded.chunks(RATE) {
        for (lane, word) in state.iter_mut().zip(block.chunks(8)) {
            *lane ^= u64::from_le_bytes(word.try_into().unwrap());
        }
        keccakf1600(&mut state);
    }
    let mut out = [0u8; 32];
    for (chunk, lane) in out.chunks_mut(8).zip(state) {
        chunk.copy_from_slice(&lane.to_le_bytes());
    }
    out
}

#[test]
fn sha3_256_is_fips_202() {
    // SHA3-256("abc").
    assert_eq!(
        sha3_256(b"abc"),
        bytes32("3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532")
    );
}

#[test]
fn every_domain_key_matches() {
    let v = vectors();
    assert_eq!(v["prefix"].as_str(), Some("aztec-pq/fr1/"));
    assert_eq!(pq1fr::PREFIX, b"aztec-pq/fr1/");
    assert_eq!(fr(&v["INF"]), INDEXED_TAIL_NEXT);
    assert_eq!(TAIL_NEXT_KEY, INDEXED_TAIL_NEXT);
    let keys = v["keys"].as_object().unwrap();
    // Domains added by addenda after the reference's table are checked by their own tests.
    assert_eq!(keys.len(), Domain::ALL.len() - ADDENDUM_DOMAINS.len() + REFERENCE_ONLY.len());
    for (name, key) in keys.iter().filter(|(n, _)| !REFERENCE_ONLY.contains(&n.as_str())) {
        assert_eq!(domain(name).key(), &bytes32(key.as_str().unwrap()), "{name}");
    }
}

#[test]
fn every_domain_sample_matches() {
    let v = vectors();
    let samples = v["H"].as_array().unwrap();
    let samples: Vec<&Value> = samples
        .iter()
        .filter(|s| !REFERENCE_ONLY.contains(&s["domain"].as_str().unwrap()))
        .collect();
    assert_eq!(samples.len(), Domain::ALL.len() - ADDENDUM_DOMAINS.len() + 3);
    for sample in samples {
        let name = sample["domain"].as_str().unwrap();
        let d = domain(name);
        let inputs: Vec<Fr> = sample["inputs"].as_array().unwrap().iter().map(fr).collect();
        assert_eq!(pq1fr::hash(d, &inputs), fr(&sample["out"]), "{name} {inputs:?}");
        if inputs.len() == 2 {
            assert_eq!(pq1fr::hash2(d, &inputs[0], &inputs[1]), fr(&sample["out"]), "{name}");
        }
        if let Some(raw) = sample["raw_blake3"].as_str() {
            assert_eq!(pq1fr::raw(d, &inputs), bytes32(raw), "{name}");
        }
    }
}

#[test]
fn the_empty_subtrees_and_small_roots_match() {
    let v = vectors();
    for (name, tree) in v["trees"].as_object().unwrap() {
        let (flavour, id) = flavour(name);
        let height = tree["height"].as_u64().unwrap() as u32;
        assert_eq!(flavour.zeros.len(), height as usize + 1, "{name}");
        assert_eq!(flavour.zeros[1], fr(&tree["Z1"]), "{name} Z1");
        assert_eq!(flavour.zeros[2], fr(&tree["Z2"]), "{name} Z2");
        assert_eq!(flavour.zeros[height as usize], fr(&tree["empty_root"]), "{name} empty root");
        let mut eager = EagerTree::<Fr>::new(id, height, flavour);
        assert_eq!(eager.root(), fr(&tree["empty_root"]), "{name}");
        for leaf in 1..=3 {
            eager.append(Fr::from_u64(leaf));
        }
        assert_eq!(eager.root(), fr(&tree["root_leaves_1_2_3"]), "{name} leaves 1, 2, 3");
    }
}

fn nullifier_leaf(key: u64) -> NullifierLeaf {
    IndexedLeaf { leaf: NullifierLeafValue { nullifier: Fr::from_u64(key) }, ..Default::default() }
}

fn public_data_leaf(key: u64) -> PublicDataLeaf {
    IndexedLeaf {
        leaf: PublicDataLeafValue { slot: Fr::from_u64(key), value: Fr::ZERO },
        ..Default::default()
    }
}

/// An insert into the genesis tree, through a partial tree over its root and a witness, gives the
/// eager tree's root, and the inserted key past every prefilled one inherits the tail sentinel.
fn insert_after_genesis<L: KeyedLeaf>(
    mut eager: EagerTree<L>,
    id: MerkleTreeId,
    height: u32,
    flavour: Flavour,
    leaf: L,
    insert: impl Fn(&mut IndexedTree<L>, &mut Recording<'_, &mut EagerTree<L>>),
    replay: impl Fn(&mut IndexedTree<L>, &mut WitnessReplay<'_>),
) {
    let start = eager.snapshot();
    let mut partial = IndexedTree::new(PartialTree::<L>::new(id, height, flavour, start));
    let mut stream = Vec::new();
    let mut source = eager.clone();
    insert(&mut partial, &mut Recording { out: &mut stream, source: &mut source });
    assert!(eager.insert(leaf));
    assert_eq!(partial.tree.root(), Ok(eager.root()));
    let (index, inserted) = eager.find(&leaf.key()).unwrap();
    assert_eq!(
        (index, inserted.next_key(), inserted.next_index()),
        (start.next_available_leaf_index, INDEXED_TAIL_NEXT, 0)
    );
    let mut replayed = IndexedTree::new(PartialTree::<L>::new(id, height, flavour, start));
    let mut witness = WitnessReplay::new(&stream);
    replay(&mut replayed, &mut witness);
    assert_eq!(replayed.tree.root(), Ok(eager.root()));
}

#[test]
fn the_indexed_trees_genesis_matches() {
    let v = vectors();
    let trees = &v["trees"];

    let tree = &trees["NULLIFIER"];
    let (height, prefill) =
        (tree["height"].as_u64().unwrap() as u32, tree["genesis_prefill"].as_u64().unwrap());
    let id = MerkleTreeId::NullifierTree;
    let eager = EagerTree::genesis(id, height, NULLIFIER, prefill, nullifier_leaf, &[]);
    assert_eq!(eager.root(), fr(&tree["genesis_root"]));
    let last = eager.get(prefill - 1);
    assert_eq!((last.next_key, last.next_index), (INDEXED_TAIL_NEXT, 0));
    assert_eq!(last.hash(), fr(&tree["genesis_leaf_last"]));
    let key = Fr::from_u64(1000);
    insert_after_genesis(
        eager,
        id,
        height,
        NULLIFIER,
        IndexedLeaf { leaf: NullifierLeafValue { nullifier: key }, ..Default::default() },
        |t, w| assert_eq!(t.insert_nullifier(&key, w), Ok(true)),
        |t, w| assert_eq!(t.insert_nullifier(&key, w), Ok(true)),
    );

    let tree = &trees["PUBLIC_DATA"];
    let (height, prefill) =
        (tree["height"].as_u64().unwrap() as u32, tree["genesis_prefill"].as_u64().unwrap());
    let id = MerkleTreeId::PublicDataTree;
    let eager = EagerTree::genesis(id, height, PUBLIC_DATA, prefill, public_data_leaf, &[]);
    assert_eq!(eager.root(), fr(&tree["genesis_root"]));
    assert_eq!(eager.get(prefill - 1).hash(), fr(&tree["genesis_leaf_last"]));
    let (slot, value) = (Fr::from_u64(1000), Fr::from_u64(5));
    insert_after_genesis(
        eager,
        id,
        height,
        PUBLIC_DATA,
        IndexedLeaf { leaf: PublicDataLeafValue { slot, value }, ..Default::default() },
        |t, w| t.write_slot(&slot, &value, w).unwrap(),
        |t, w| t.write_slot(&slot, &value, w).unwrap(),
    );
}

#[test]
fn the_note_hash_path_matches() {
    let v = vectors();
    let path = &v["note_hash_path"];
    let leaves: Vec<Fr> = path["leaves"].as_array().unwrap().iter().map(fr).collect();
    let siblings: Vec<Fr> = path["siblings"].as_array().unwrap().iter().map(fr).collect();
    let index = path["index"].as_u64().unwrap();
    let mut eager = EagerTree::<Fr>::new(MerkleTreeId::NoteHashTree, 42, NOTE_HASH);
    for leaf in &leaves {
        eager.append(*leaf);
    }
    assert_eq!(eager.root(), fr(&path["root"]));
    let mut computed = [Fr::ZERO; 42];
    eager.siblings_of(index, &mut computed);
    assert_eq!(computed.as_slice(), siblings.as_slice());
    let mut hash = leaves[index as usize];
    for (level, sibling) in siblings.iter().enumerate() {
        hash = if (index >> level) & 1 == 0 {
            NOTE_HASH.node(hash, *sibling)
        } else {
            NOTE_HASH.node(*sibling, hash)
        };
    }
    assert_eq!(hash, fr(&path["root"]));
}

#[test]
fn the_silo_chain_matches() {
    let v = vectors();
    let s = &v["silo"];
    let contract = fr(&s["contract"]);
    let siloed = silo_note_hash(&contract, &fr(&s["inner_note_hash"]));
    assert_eq!(siloed, fr(&s["siloed_note_hash"]));
    let first_nullifier = fr(&s["first_nullifier"]);
    let index = s["index"].as_u64().unwrap();
    assert_eq!(
        pq1fr::hash2(Domain::NoteHashNonce, &first_nullifier, &Fr::from_u64(index)),
        fr(&s["nonce"])
    );
    assert_eq!(make_unique_note_hash(&siloed, &first_nullifier, index), fr(&s["unique_note_hash"]));
    assert_eq!(silo_nullifier(&contract, &fr(&s["inner_nullifier"])), fr(&s["siloed_nullifier"]));
    assert_eq!(compute_leaf_slot(&contract, &fr(&s["storage_slot"])), fr(&s["leaf_slot"]));
    let map_slot = fr(&s["storage_slot"]);
    assert_eq!(
        pq1fr::hash2(Domain::PublicStorageMapSlot, &map_slot, &contract),
        fr(&s["map_slot_99_key_caddr"])
    );
    // The protocol's map slots are the same map slot derivation.
    assert_eq!(
        fee_juice_balance_slot(&contract),
        pq1fr::hash2(Domain::PublicStorageMapSlot, &FEE_JUICE_BALANCES_SLOT, &contract)
    );
    assert_eq!(
        contract_update_slot(&contract),
        pq1fr::hash2(Domain::PublicStorageMapSlot, &UPDATED_CLASS_IDS_SLOT, &contract)
    );
}

#[test]
fn the_contract_derivation_matches() {
    let v = vectors();
    let c = &v["contract"];
    let functions: Vec<(Fr, Fr)> =
        c["functions"].as_array().unwrap().iter().map(|f| (fr(&f[0]), fr(&f[1]))).collect();
    // The program ids are T253 of 32-byte digests: bytes 0..32 and 32..64.
    let digest: [u8; 32] = core::array::from_fn(|i| i as u8);
    assert_eq!(functions[0].1, pq1fr::t253(&digest));
    let root = compute_private_functions_root(&functions);
    assert_eq!(root, fr(&c["private_functions_root"]));
    // The leaves are sorted by selector, whatever order they are given in (SPEC rev 2 §7.4).
    let reversed: Vec<(Fr, Fr)> = functions.iter().rev().copied().collect();
    assert_eq!(compute_private_functions_root(&reversed), root);
    let class_id = compute_contract_class_id(
        &fr(&c["artifact_hash"]),
        &root,
        &fr(&c["public_bytecode_commitment"]),
    );
    assert_eq!(class_id, fr(&c["class_id"]));

    // The account's keys from its secret (S4), the incoming viewing key from its ML-KEM key.
    let sk = fr(&c["sk"]);
    let master = |kind: u64| pq1fr::hash2(Domain::MasterSecret, &sk, &Fr::from_u64(kind));
    let ek: Vec<u8> = (0..1184u32).map(|i| (7 * i) as u8).collect();
    let keys = PublicKeys {
        nullifier_key_hash: pq1fr::hash(Domain::NpkM, &[master(1)]),
        incoming_viewing_key_hash: pq1fr::t253(&sha3_256(&ek)),
        outgoing_viewing_key_hash: pq1fr::hash(Domain::OvpkM, &[master(2)]),
        tagging_key_hash: pq1fr::hash(Domain::TpkM, &[master(3)]),
        message_signing_key_hash: pq1fr::hash(Domain::MspkM, &[master(4)]),
        fallback_key_hash: Fr::ZERO,
    };
    let expected = &c["public_keys"];
    assert_eq!(keys.nullifier_key_hash, fr(&expected["npk_hash"]));
    assert_eq!(keys.incoming_viewing_key_hash, fr(&expected["ivpk_hash"]));
    assert_eq!(keys.outgoing_viewing_key_hash, fr(&expected["ovpk_hash"]));
    assert_eq!(keys.tagging_key_hash, fr(&expected["tpk_hash"]));
    assert_eq!(keys.message_signing_key_hash, fr(&expected["mspk_hash"]));
    assert_eq!(keys.fallback_key_hash, fr(&expected["fallback_hash"]));
    assert_eq!(compute_public_keys_hash(&keys), fr(&c["public_keys_hash"]));

    let instance = ContractInstance {
        salt: fr(&c["salt"]),
        deployer: fr(&c["deployer"]),
        current_contract_class_id: class_id,
        original_contract_class_id: class_id,
        initialization_hash: fr(&c["initialization_hash"]),
        immutables_hash: fr(&c["immutables_hash"]),
        public_keys: keys,
    };
    assert_eq!(compute_contract_address(&instance, &InPlace), Some(fr(&c["address"])));
}

/// The canonical genesis (SPEC rev 3 §8, `genesis.py`): the protocol contracts' pq1-fr class ids,
/// derived addresses and registration nullifiers from their class preimages, the seeds and genesis
/// root, the protocol contracts hash, and the constants `aztec-core` pins for them.
#[test]
fn the_canonical_genesis_matches() {
    use aztec_core::constants::{
        CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, GENESIS_ARCHIVE_ROOT,
        GENESIS_BLOCK_HEADER_HASH, GENESIS_NULLIFIER_PADDING, GENESIS_NULLIFIER_TREE_ROOT,
        GENESIS_PROTOCOL_NULLIFIERS, MAX_PROTOCOL_CONTRACTS, PROTOCOL_CONTRACT_DERIVED_ADDRESSES,
        PROTOCOL_CONTRACTS_HASH,
    };
    use aztec_core::hashing::protocol_contracts_hash;
    let v = vectors();
    let g = &v["genesis_canonical"];
    let class_registry = Fr::from_u64(1);
    assert_eq!(CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, Fr::from_u64(2));
    let mut seeds = Vec::new();
    let mut derived = [Fr::ZERO; MAX_PROTOCOL_CONTRACTS];
    for c in g["protocol_contracts"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let functions: Vec<(Fr, Fr)> = c["private_functions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (fr(&f[0]), fr(&f[1])))
            .collect();
        let root = compute_private_functions_root(&functions);
        assert_eq!(root, fr(&c["private_functions_root"]), "{name}");
        let class_id = compute_contract_class_id(
            &fr(&c["artifact_hash"]),
            &root,
            &fr(&c["public_bytecode_commitment"]),
        );
        assert_eq!(class_id, fr(&c["class_id"]), "{name}");
        let magic = Fr::from_u64(c["magic_address"].as_u64().unwrap());
        // Salt 1, the magic address as deployer, no initializer, no immutables, no keys.
        let instance = ContractInstance {
            salt: Fr::ONE,
            deployer: magic,
            current_contract_class_id: class_id,
            original_contract_class_id: class_id,
            initialization_hash: Fr::ZERO,
            immutables_hash: Fr::ZERO,
            public_keys: PublicKeys::default(),
        };
        let address = compute_contract_address(&instance, &InPlace).unwrap();
        assert_eq!(address, fr(&c["derived_address"]), "{name}");
        let index = c["magic_address"].as_u64().unwrap() as usize - 1;
        derived[index] = address;
        assert_eq!(PROTOCOL_CONTRACT_DERIVED_ADDRESSES[index], address, "{name}");
        let class_nullifier = silo_nullifier(&class_registry, &class_id);
        let instance_nullifier =
            silo_nullifier(&CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, &magic);
        assert_eq!(class_nullifier, fr(&c["class_nullifier"]), "{name}");
        assert_eq!(instance_nullifier, fr(&c["instance_nullifier"]), "{name}");
        seeds.extend([class_nullifier, instance_nullifier]);
    }
    seeds.sort_by_key(Fr::to_be_bytes);
    let expected: Vec<Fr> = g["protocol_nullifiers"].as_array().unwrap().iter().map(fr).collect();
    assert_eq!(seeds, expected);
    assert_eq!(seeds, GENESIS_PROTOCOL_NULLIFIERS);
    let addresses: Vec<Fr> = g["derived_addresses"].as_array().unwrap().iter().map(fr).collect();
    assert_eq!(addresses, derived);
    assert_eq!(protocol_contracts_hash(&derived), fr(&g["protocol_contracts_hash"]));
    assert_eq!(PROTOCOL_CONTRACTS_HASH, fr(&g["protocol_contracts_hash"]));

    let tree = &g["nullifier_tree"];
    assert_eq!(tree["padding"].as_u64(), Some(GENESIS_NULLIFIER_PADDING));
    let leaves: Vec<NullifierLeaf> = seeds
        .iter()
        .map(|&nullifier| IndexedLeaf {
            leaf: NullifierLeafValue { nullifier },
            ..Default::default()
        })
        .collect();
    let eager = EagerTree::genesis(
        MerkleTreeId::NullifierTree,
        42,
        NULLIFIER,
        tree["prefill"].as_u64().unwrap(),
        nullifier_leaf,
        &leaves,
    );
    assert_eq!(eager.root(), fr(&tree["root"]));
    assert_eq!(GENESIS_NULLIFIER_TREE_ROOT, fr(&tree["root"]));
    let measured = &g["poseidon2_measured"];
    assert_eq!(GENESIS_BLOCK_HEADER_HASH, fr(&measured["block_header_hash"]));
    assert_eq!(GENESIS_ARCHIVE_ROOT, fr(&measured["archive_root"]));
}

#[test]
fn the_new_domains_hash_where_they_are_used() {
    use aztec_core::constants::CONTRACT_CLASS_LOG_HEADER_LENGTH;
    use aztec_core::hashing::{contract_class_log_hash, public_calldata_hash};
    let calldata = [Fr::from_u64(1), Fr::from_u64(2), Fr::from_u64(3)];
    assert_eq!(public_calldata_hash(&calldata), pq1fr::hash(Domain::PublicCalldata, &calldata));
    assert_ne!(public_calldata_hash(&calldata), pq1fr::hash(Domain::FunctionArgs, &calldata));
    let header = [Fr::from_u64(9); CONTRACT_CLASS_LOG_HEADER_LENGTH];
    let digest = Fr::from_u64(10);
    let mut inputs = header.to_vec();
    inputs.push(digest);
    assert_eq!(
        contract_class_log_hash(&header, &digest),
        pq1fr::hash(Domain::ContractClassLogHash, &inputs)
    );
}

/// The protocol nullifier against the addendum's vectors (leanVM-bake pxe/t253x-1205 e366aa5a2f,
/// `docs/integration/pq1fr-protocol-nullifier.md`, copied to `data/pq1fr_protocol_nullifier.json`).
#[test]
fn protocol_nullifier_matches_the_addendum() {
    use aztec_core::hashing::{NULL_MSG_SENDER_CONTRACT_ADDRESS, compute_protocol_nullifier};
    let v: Value = serde_json::from_str(include_str!("data/pq1fr_protocol_nullifier.json"))
        .expect("parses the vectors");
    let key = v["key"].as_str().expect("the key");
    let hex: String = Domain::ProtocolNullifier.key().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, key);
    assert_eq!(NULL_MSG_SENDER_CONTRACT_ADDRESS, fr(&v["null_msg_sender"]));
    assert_eq!(NULL_MSG_SENDER_CONTRACT_ADDRESS, -Fr::ONE);
    let cases = v["vectors"].as_array().expect("vectors");
    assert_eq!(cases.len(), 7);
    for case in cases {
        let (origin, chain_id, version, salt) =
            (fr(&case["origin"]), fr(&case["chain_id"]), fr(&case["version"]), fr(&case["salt"]));
        let raw = pq1fr::raw(Domain::ProtocolNullifier, &[origin, chain_id, version, salt]);
        let raw_hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(raw_hex, case["inner_raw_blake3"].as_str().expect("raw"), "{}", case["name"]);
        let inner = pq1fr::hash(Domain::ProtocolNullifier, &[origin, chain_id, version, salt]);
        assert_eq!(inner, fr(&case["inner"]), "{}", case["name"]);
        assert_eq!(
            compute_protocol_nullifier(&origin, &chain_id, &version, &salt),
            fr(&case["protocol_nullifier"]),
            "{}",
            case["name"]
        );
    }
}
