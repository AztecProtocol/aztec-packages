//! The epoch program's values for the L1 contracts' tests: the file [`PATH`], written by
//! `avm-sim epoch l1-fixture` from an epoch fixture and the program's run on it.
//!
//! It holds each checkpoint's header, with the fields of Solidity's `ProposedHeader`
//! (`l1-contracts/src/core/libraries/rollup/ProposedHeaderLib.sol`), and its hash; every value of
//! the output, by name; the output's encoding; and the digest. Each header is the node's, from the
//! fixture's `fixture.json`, and must be the one the program built.
//!
//! Foundry decodes a JSON object into a struct by the order of its keys, sorted as `serde_json`
//! writes them. Hex is lowercase with `0x`: 32-byte values have 64 digits, addresses 40, points 96.
//! Integers are JSON numbers, each checked to fit in 64 bits.

use std::format;
use std::path::Path;
use std::string::{String, ToString};
use std::vec::Vec;

use avm_sim_crypto::Fr;
use serde_json::{Value, json};

use crate::Outcome;
use crate::checkpoint::CheckpointHeader;
use crate::fixture::{array, hex_bytes, integer, read_json};

/// The file, relative to the repository's root.
pub const PATH: &str = "l1-contracts/test/fixtures/epoch_program.json";

fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("0x{digits}")
}

fn word(f: &Fr) -> String {
    hex(&f.to_be_bytes())
}

fn u64_of(f: &Fr, name: &str) -> Result<u64, String> {
    f.to_u64().ok_or_else(|| format!("{name} does not fit in 64 bits: {f}"))
}

fn u64_of_u128(v: u128, name: &str) -> Result<u64, String> {
    u64::try_from(v).map_err(|_| format!("{name} does not fit in 64 bits: {v}"))
}

/// An Ethereum address held in a field.
fn address(f: &Fr, name: &str) -> Result<String, String> {
    let bytes = f.to_be_bytes();
    if bytes[..12].iter().any(|b| *b != 0) {
        return Err(format!("{name} is not an address: {f}"));
    }
    Ok(hex(&bytes[12..]))
}

/// The program's checkpoint header, in the file's form.
fn header_json(h: &CheckpointHeader) -> Result<Value, String> {
    Ok(json!({
        "lastArchiveRoot": word(&h.last_archive_root),
        "blockHeadersHash": word(&h.block_headers_hash),
        "blobsHash": word(&h.blobs_hash),
        "inboxRollingHash": word(&h.inbox_rolling_hash),
        "outHash": word(&h.epoch_out_hash),
        "slotNumber": u64_of(&h.slot_number, "slotNumber")?,
        "timestamp": h.timestamp,
        "coinbase": address(&h.coinbase, "coinbase")?,
        "feeRecipient": word(&h.fee_recipient),
        "gasFees": {
            "feePerDaGas": u64_of_u128(h.gas_fees.fee_per_da_gas, "feePerDaGas")?,
            "feePerL2Gas": u64_of_u128(h.gas_fees.fee_per_l2_gas, "feePerL2Gas")?,
        },
        "totalManaUsed": u64_of(&h.total_mana_used, "totalManaUsed")?,
        "accumulatedFees": u64_of(&h.accumulated_fees, "accumulatedFees")?,
    }))
}

/// A field of `fixture.json`: 32 bytes or fewer, big-endian hex.
fn node_field(v: &Value, key: &str) -> Result<Fr, String> {
    let text = v[key].as_str().ok_or_else(|| format!("no field `{key}`"))?;
    let bytes = hex_bytes(text)?;
    let mut word = [0u8; 32];
    let start = 32usize.checked_sub(bytes.len()).ok_or_else(|| format!("`{key}` is too long"))?;
    word[start..].copy_from_slice(&bytes);
    Fr::from_be_bytes_canonical(&word).ok_or_else(|| format!("`{key}` is not a field: {text}"))
}

/// A checkpoint header of `fixture.json`, as the node proposed it, in the file's form.
fn node_header_json(v: &Value) -> Result<Value, String> {
    let number = |key: &str| integer(&v[key]).map_err(|e| format!("`{key}`: {e}"));
    Ok(json!({
        "lastArchiveRoot": word(&node_field(v, "lastArchiveRoot")?),
        "blockHeadersHash": word(&node_field(v, "blockHeadersHash")?),
        "blobsHash": word(&node_field(v, "blobsHash")?),
        "inboxRollingHash": word(&node_field(v, "inboxRollingHash")?),
        "outHash": word(&node_field(v, "epochOutHash")?),
        "slotNumber": number("slotNumber")?,
        "timestamp": number("timestamp")?,
        "coinbase": address(&node_field(v, "coinbase")?, "coinbase")?,
        "feeRecipient": word(&node_field(v, "feeRecipient")?),
        "gasFees": { "feePerDaGas": number("feePerDaGas")?, "feePerL2Gas": number("feePerL2Gas")? },
        "totalManaUsed": u64_of(&node_field(v, "totalManaUsed")?, "totalManaUsed")?,
        "accumulatedFees": u64_of(&node_field(v, "accumulatedFees")?, "accumulatedFees")?,
    }))
}

/// The file's contents, from the epoch fixture in `dir` and the program's run on it, `outcome`.
pub fn file(dir: &Path, outcome: &Outcome) -> Result<String, String> {
    let fixture = read_json(&dir.join("fixture.json"))?;
    let node = array(&fixture, "checkpoints")?;
    let out = &outcome.output;
    if node.len() != outcome.checkpoint_headers.len() {
        return Err("the fixture's checkpoints and the program's differ in number".into());
    }
    let mut checkpoints = Vec::with_capacity(node.len());
    for (k, ((c, program), hash)) in
        node.iter().zip(&outcome.checkpoint_headers).zip(&out.checkpoint_header_hashes).enumerate()
    {
        let header = node_header_json(&c["header"]).map_err(|e| format!("checkpoint {k}: {e}"))?;
        if header != header_json(program)? {
            return Err(format!("checkpoint {k}: the node's header differs from the program's"));
        }
        if node_field(c, "headerHash")? != *hash {
            return Err(format!(
                "checkpoint {k}: the node's header hash differs from the program's"
            ));
        }
        checkpoints.push(json!({ "header": header, "headerHash": word(hash) }));
    }

    let c = &out.constants;
    let output = json!({
        "blobD": hex(&out.blob_d.compress()),
        "blobE": hex(&out.blob_e.compress()),
        "chainId": word(&c.chain_id),
        "checkpointHeaderHashes": out.checkpoint_header_hashes.iter().map(word).collect::<Vec<_>>(),
        "endInboxRollingHash": word(&out.end_inbox_rolling_hash),
        "fees": out
            .fees
            .iter()
            .map(|fee| json!({ "amount": word(&fee.amount), "coinbase": word(&fee.coinbase) }))
            .collect::<Vec<_>>(),
        "newArchiveRoot": word(&out.new_archive_root),
        "outHash": word(&out.out_hash),
        "previousArchiveRoot": word(&out.previous_archive_root),
        "previousInboxRollingHash": word(&out.previous_inbox_rolling_hash),
        "protocolContractsHash": word(&c.protocol_contracts_hash),
        "proverId": word(&c.prover_id),
        "version": word(&c.version),
        "vkTreeRoot": word(&c.vk_tree_root),
    });
    let json = json!({
        "checkpoints": checkpoints,
        "digest": hex(&outcome.digest),
        "encoding": hex(&out.encode()),
        "output": output,
    });
    Ok(serde_json::to_string_pretty(&json).map_err(|e| e.to_string())? + "\n")
}
