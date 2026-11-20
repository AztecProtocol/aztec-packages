//! The epoch program's message hashes, the out hash and the inbox rolling hash, against
//! `testdata/messages/vectors.json`, which `scripts/gen_message_vectors.mjs` makes with the node's
//! own functions.

use avm_sim_crypto::Fr;
use avm_sim_epoch::inbox;
use avm_sim_epoch::out_hash::{EpochTree, block_out_hash, checkpoint_out_hash, tx_out_hash};
use avm_sim_tests::testdata_dir;
use serde_json::Value;

fn vectors() -> Value {
    let path = testdata_dir().join("messages/vectors.json");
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
    v.as_array().expect("an array").iter().map(field).collect()
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().expect("an array")
}

fn block(txs: &Value) -> Fr {
    let tx_out_hashes: Vec<Fr> = list(txs).iter().map(|m| tx_out_hash(&fields(m))).collect();
    block_out_hash(&tx_out_hashes)
}

fn checkpoint(blocks: &Value) -> Fr {
    let block_out_hashes: Vec<Fr> = list(blocks).iter().map(block).collect();
    checkpoint_out_hash(&block_out_hashes)
}

#[test]
fn the_transaction_out_hashes_are_the_nodes() {
    let vectors = vectors();
    for (i, v) in list(&vectors["tx"]).iter().enumerate() {
        assert_eq!(tx_out_hash(&fields(&v["messages"])), field(&v["out_hash"]), "tx vector {i}");
    }
}

#[test]
fn the_block_out_hashes_are_the_nodes() {
    let vectors = vectors();
    for (i, v) in list(&vectors["block"]).iter().enumerate() {
        assert_eq!(block(&v["txs"]), field(&v["out_hash"]), "block vector {i}");
    }
}

#[test]
fn the_checkpoint_out_hashes_are_the_nodes() {
    let vectors = vectors();
    for (i, v) in list(&vectors["checkpoint"]).iter().enumerate() {
        assert_eq!(checkpoint(&v["blocks"]), field(&v["out_hash"]), "checkpoint vector {i}");
    }
}

/// The root after each checkpoint is the node's accumulated out hash of the checkpoints up to it,
/// and the last is the node's epoch out hash.
#[test]
fn the_epoch_out_hashes_are_the_nodes() {
    let vectors = vectors();
    for (i, v) in list(&vectors["epoch"]).iter().enumerate() {
        let out_hashes: Vec<Fr> = list(&v["checkpoints"]).iter().map(checkpoint).collect();
        assert_eq!(out_hashes, fields(&v["checkpoint_out_hashes"]), "epoch vector {i}");
        let mut tree = EpochTree::default();
        let roots: Vec<Fr> =
            out_hashes.iter().map(|h| tree.append(*h).expect("not full")).collect();
        assert_eq!(roots, fields(&v["roots"]), "epoch vector {i}");
        assert_eq!(roots.last(), Some(&field(&v["out_hash"])), "epoch vector {i}");
    }
}

#[test]
fn the_inbox_rolling_hashes_are_the_nodes() {
    let vectors = vectors();
    for (i, v) in list(&vectors["inbox"]).iter().enumerate() {
        let end = inbox::accumulate(field(&v["start"]), &fields(&v["leaves"]));
        assert_eq!(end, field(&v["end"]), "inbox vector {i}");
    }
}
