//! What the builder takes: the epoch's start, and its blocks, transactions and checkpoints as the
//! node has them. The types are serde types in the guest's word encoding
//! ([`avm_guest::codec`]), so that a log of them is a file ([`write_records`], [`read_records`]),
//! and a service can carry the same shapes as its requests.

use std::fs;
use std::path::Path;

use avm_guest::codec;
use aztec_core::types::{ProtocolContracts, byte_string};
use aztec_crypto::Fr;
use aztec_epoch::checkpoint::CheckpointHeader;
use aztec_epoch::header::BlockHeader;
use aztec_epoch::input::{Constants, Hints};
use aztec_epoch::kernel::TxKind;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Where the epoch starts.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct EpochStart {
    /// The chain id, version, VK tree root, protocol contracts hash and prover id.
    pub constants: Constants,
    /// The protocol contracts' derived addresses, which every public transaction's simulation
    /// takes.
    pub protocol_contracts: ProtocolContracts,
    /// The header of the block before the epoch, whose state the epoch starts from. The first
    /// block of the epoch is the one after it.
    pub previous_block: BlockHeader,
    /// The archive root the epoch starts from and the inbox rolling hash before it.
    pub hints: Hints,
}

impl EpochStart {
    /// The number of the epoch's first block.
    pub fn first_block(&self) -> u32 {
        self.previous_block.global_variables.block_number + 1
    }
}

/// The calldata of one enqueued public call, with the hash the kernel's call request holds.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct CalldataEntry {
    pub hash: Fr,
    pub values: Vec<Fr>,
}

/// A transaction as the node has it: what the builder needs of it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TxInput {
    pub kind: TxKind,
    /// The Chonk proof as bb writes it: the kernel's public inputs, then the proof, 32-byte
    /// big-endian fields.
    #[serde(with = "byte_string")]
    pub proof: Vec<u8>,
    /// The calldata of the public calls, matched to the kernel's call requests by hash.
    pub calldata: Vec<CalldataEntry>,
    /// The fields of the transaction's contract class log, if it has one.
    pub contract_class_log: Option<Vec<Fr>>,
}

/// A block as the node has it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BlockInput {
    /// The node's header, which the block the builder computes must equal.
    pub header: BlockHeader,
    /// The L1-to-L2 messages the block appends, in the order the Inbox received them.
    pub l1_to_l2_messages: Vec<Fr>,
    pub txs: Vec<TxInput>,
}

/// A checkpoint as the node has it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CheckpointInput {
    /// The node's header, whose hash L1 stores and which the checkpoint the builder computes must
    /// equal.
    pub header: CheckpointHeader,
}

/// One request to the builder, in the order they are made: a log of them is an epoch.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Record {
    Start(Box<EpochStart>),
    Block(Box<BlockInput>),
    EndCheckpoint(Box<CheckpointInput>),
}

/// A [`Record`] by reference, which encodes as the [`Record`] it borrows from, so that a request
/// can be logged without a copy.
#[derive(Serialize)]
#[serde(rename = "Record")]
pub enum RecordRef<'a> {
    Start(&'a EpochStart),
    Block(&'a BlockInput),
    EndCheckpoint(&'a CheckpointInput),
}

/// `value` encoded in the guest's word encoding, as bytes.
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    let words = codec::encode(value).map_err(|e| format!("encoding: {e}"))?;
    Ok(codec::to_bytes(&words))
}

/// The values that [`encode`]d bytes hold one after the other.
pub fn decode_all<T: DeserializeOwned>(bytes: &[u8]) -> Result<Vec<T>, String> {
    let words = codec::from_bytes(bytes).map_err(|e| format!("decoding: {e}"))?;
    let mut rest = words.as_slice();
    let mut values = Vec::new();
    while !rest.is_empty() {
        let (value, tail) = codec::decode_prefix(rest).map_err(|e| format!("decoding: {e}"))?;
        values.push(value);
        rest = tail;
    }
    Ok(values)
}

/// Writes `records` to `path`, one after the other.
pub fn write_records(path: &Path, records: &[Record]) -> Result<(), String> {
    let mut bytes = Vec::new();
    for record in records {
        bytes.extend(encode(record)?);
    }
    fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The records of the file at `path`.
pub fn read_records(path: &Path) -> Result<Vec<Record>, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_all(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Record> {
        let tx = TxInput {
            kind: TxKind::Public,
            proof: vec![1, 2, 3, 4, 5, 6, 7, 8, 9],
            calldata: vec![CalldataEntry { hash: Fr::from_u64(5), values: vec![Fr::from_u64(6)] }],
            contract_class_log: Some(vec![Fr::from_u64(7)]),
        };
        let private = TxInput {
            kind: TxKind::Private,
            proof: Vec::new(),
            calldata: Vec::new(),
            contract_class_log: None,
        };
        vec![
            Record::Start(Box::default()),
            Record::Block(Box::new(BlockInput {
                header: BlockHeader::default(),
                l1_to_l2_messages: vec![Fr::from_u64(1), Fr::from_u64(2)],
                txs: vec![tx, private],
            })),
            Record::EndCheckpoint(Box::new(CheckpointInput {
                header: CheckpointHeader {
                    last_archive_root: Fr::from_u64(3),
                    block_headers_hash: Fr::ZERO,
                    blobs_hash: Fr::ZERO,
                    inbox_rolling_hash: Fr::ZERO,
                    epoch_out_hash: Fr::ZERO,
                    slot_number: Fr::from_u64(4),
                    timestamp: 12,
                    coinbase: Fr::ZERO,
                    fee_recipient: Fr::ZERO,
                    gas_fees: Default::default(),
                    total_mana_used: Fr::ZERO,
                    accumulated_fees: Fr::ZERO,
                },
            })),
        ]
    }

    #[test]
    fn a_log_of_records_roundtrips_through_a_file() {
        let path = std::env::temp_dir().join("aztec-epoch-builder-records-test.bin");
        write_records(&path, &sample()).unwrap();
        let read = read_records(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(read, sample());
    }

    #[test]
    fn a_record_by_reference_encodes_as_the_record() {
        for record in sample() {
            let by_reference = match &record {
                Record::Start(start) => RecordRef::Start(start),
                Record::Block(block) => RecordRef::Block(block),
                Record::EndCheckpoint(end) => RecordRef::EndCheckpoint(end),
            };
            assert_eq!(encode(&by_reference).unwrap(), encode(&record).unwrap());
        }
    }

    #[test]
    fn a_truncated_log_is_rejected() {
        let mut bytes = Vec::new();
        for record in sample() {
            bytes.extend(encode(&record).unwrap());
        }
        bytes.truncate(bytes.len() - 8);
        assert!(decode_all::<Record>(&bytes).is_err());
    }
}
