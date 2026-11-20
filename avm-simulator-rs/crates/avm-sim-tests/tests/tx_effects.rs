//! The epoch program's tx effects tree against `testdata/tx_effects/vectors.json`, which
//! `scripts/gen_tx_effects_vectors.mjs` makes with the node's own functions: each transaction's
//! blob fields, category hashes, categories hash and leaf, and blocks' roots.

use avm_sim_core::hashing::{contract_class_log_hash, contract_class_log_payload_digest};
use avm_sim_core::types::{PublicDataWrite, PublicLog};
use avm_sim_crypto::Fr;
use avm_sim_epoch::blob_data::{ClassLog, TxEffect};
use avm_sim_epoch::tx_effects;
use avm_sim_tests::testdata_dir;
use serde_json::Value;

fn vectors() -> Value {
    let path = testdata_dir().join("tx_effects/vectors.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("reads")).expect("parses")
}

fn field(v: &Value) -> Fr {
    let text = v.as_str().expect("a field").trim_start_matches("0x");
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect();
    Fr::from_be_bytes_canonical(&bytes.try_into().expect("32 bytes")).expect("canonical")
}

fn fields(v: &Value) -> Vec<Fr> {
    list(v).iter().map(field).collect()
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().expect("an array")
}

/// A vector's transaction effects, owned.
struct Effects {
    reverted: bool,
    tx_hash: Fr,
    fee: Fr,
    note_hashes: Vec<Fr>,
    nullifiers: Vec<Fr>,
    messages: Vec<Fr>,
    writes: Vec<PublicDataWrite>,
    private_logs: Vec<Vec<Fr>>,
    public_logs: Vec<PublicLog>,
    class_log: Option<(Fr, Vec<Fr>, Fr)>,
}

impl Effects {
    fn of(v: &Value) -> Effects {
        let class_log = &v["contract_class_log"];
        Effects {
            reverted: v["revert_code"].as_u64().expect("a revert code") != 0,
            tx_hash: field(&v["tx_hash"]),
            fee: field(&v["transaction_fee"]),
            note_hashes: fields(&v["note_hashes"]),
            nullifiers: fields(&v["nullifiers"]),
            messages: fields(&v["l2_to_l1_message_hashes"]),
            writes: list(&v["public_data_writes"])
                .iter()
                .map(|w| PublicDataWrite {
                    leaf_slot: field(&w["slot"]),
                    value: field(&w["value"]),
                })
                .collect(),
            private_logs: list(&v["private_logs"]).iter().map(fields).collect(),
            public_logs: list(&v["public_logs"])
                .iter()
                .map(|l| PublicLog {
                    fields: fields(&l["fields"]),
                    contract_address: field(&l["contract_address"]),
                })
                .collect(),
            class_log: (!class_log.is_null()).then(|| {
                (
                    field(&class_log["contract_address"]),
                    fields(&class_log["fields"]),
                    field(&class_log["hash"]),
                )
            }),
        }
    }

    /// The blob fields and the leaf the epoch program writes for these effects.
    fn write(&self) -> (Vec<Fr>, Fr) {
        let private_logs: Vec<&[Fr]> = self.private_logs.iter().map(Vec::as_slice).collect();
        let effect =
            TxEffect {
                reverted: self.reverted,
                tx_hash: self.tx_hash,
                transaction_fee: self.fee,
                note_hashes: &self.note_hashes,
                nullifiers: &self.nullifiers,
                l2_to_l1_msgs: &self.messages,
                public_data_writes: &self.writes,
                private_logs: &private_logs,
                public_logs: &self.public_logs,
                contract_class_log: self.class_log.as_ref().map(|(address, fields, hash)| {
                    ClassLog { contract_address: *address, hash: *hash, fields }
                }),
            };
        let mut out = Vec::new();
        let leaf = effect.write(&mut out).expect("fits");
        (out, leaf)
    }

    /// The seven categories' preimages, as the node defines them.
    fn categories(&self) -> [Vec<Fr>; tx_effects::CATEGORIES] {
        [
            self.note_hashes.clone(),
            self.nullifiers.clone(),
            self.messages.clone(),
            self.writes.iter().flat_map(|w| [w.leaf_slot, w.value]).collect(),
            self.private_logs
                .iter()
                .flat_map(|log| std::iter::once(Fr::from_u64(log.len() as u64)).chain(log.clone()))
                .collect(),
            self.public_logs
                .iter()
                .flat_map(|log| {
                    [Fr::from_u64(log.fields.len() as u64), log.contract_address]
                        .into_iter()
                        .chain(log.fields.clone())
                })
                .collect(),
            self.class_log.iter().flat_map(|(address, _, hash)| [*address, *hash]).collect(),
        ]
    }
}

/// Each transaction's blob fields and leaf, as the program writes them, are the node's, and so are
/// its category hashes and categories hash.
#[test]
fn the_transactions_leaves_are_the_nodes() {
    let vectors = vectors();
    for (i, v) in list(&vectors["tx_effects"]).iter().enumerate() {
        let effects = Effects::of(v);
        let (blob_fields, leaf) = effects.write();
        assert_eq!(blob_fields, fields(&v["blob_fields"]), "tx {i}: blob fields");
        let categories = effects.categories().map(|c| tx_effects::category_hash(&c));
        assert_eq!(categories.to_vec(), fields(&v["category_hashes"]), "tx {i}: category hashes");
        let categories_hash = tx_effects::categories_hash(blob_fields[0], effects.fee, &categories);
        assert_eq!(categories_hash, field(&v["categories_hash"]), "tx {i}: categories hash");
        assert_eq!(tx_effects::leaf(effects.tx_hash, categories_hash), leaf, "tx {i}");
        assert_eq!(leaf, field(&v["leaf"]), "tx {i}: leaf");
    }
}

/// The class log's hash in the vectors is its kernel hash: of its header and its payload's digest.
#[test]
fn the_class_logs_hashes_are_of_their_fields() {
    let vectors = vectors();
    for v in list(&vectors["tx_effects"]) {
        if let Some((_, fields, hash)) = Effects::of(v).class_log {
            let (header, payload) = fields.split_first_chunk().expect("a header");
            let digest = contract_class_log_payload_digest(payload);
            assert_eq!(contract_class_log_hash(header, &digest), hash);
        }
    }
}

#[test]
fn the_blocks_roots_are_the_nodes() {
    let vectors = vectors();
    let txs = list(&vectors["tx_effects"]);
    for (i, block) in list(&vectors["blocks"]).iter().enumerate() {
        let leaves: Vec<Fr> = list(&block["txs"])
            .iter()
            .map(|t| Effects::of(&txs[t.as_u64().expect("an index") as usize]).write().1)
            .collect();
        assert_eq!(leaves, fields(&block["leaves"]), "block {i}: leaves");
        assert_eq!(tx_effects::root(&leaves), field(&block["root"]), "block {i}: root");
    }
}
