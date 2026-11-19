//! Loads an epoch fixture directory (`scripts/gen_epoch_fixture.sh`) as the frames of an input.
//!
//! The directory holds `fixture.json` (the epoch's constants, the hinted output fields, and the
//! checkpoints with their blocks and transactions), `vks/{private,public}`, and for each
//! transaction its directory with `public_inputs` and `proof`, and `avm_inputs.bin` for a public
//! one. Each public transaction's simulation input is made here from its AVM inputs, by simulating
//! it natively to record its DB answers.

use std::format;
use std::fs;
use std::path::Path;
use std::string::{String, ToString};
use std::vec::Vec;

use avm_sim_core::BatchBytecodes;
use avm_sim_core::types::{GasFees, GlobalVariables};
use avm_sim_crypto::Fr;
use avm_sim_guest::GuestInput;
use serde_json::Value;

use crate::input::{self, Block, Checkpoint, Constants, FORMAT_VERSION, Frame, Header, Hints};
use crate::kernel::TxKind;
use crate::tie::parse_tx_hash;

/// The frames of the input of the fixture in `dir`, with its checkpoints repeated `repeat` times,
/// one copy after another, to make larger inputs out of a small fixture.
pub fn load(dir: &Path, repeat: usize) -> Result<Vec<Frame>, String> {
    let json = fs::read_to_string(dir.join("fixture.json"))
        .map_err(|e| format!("{}: {e}", dir.join("fixture.json").display()))?;
    let fixture: Value = serde_json::from_str(&json).map_err(|e| format!("fixture.json: {e}"))?;
    let constants = Constants {
        chain_id: field(&fixture, "chainId")?,
        version: field(&fixture, "version")?,
        vk_tree_root: field(&fixture, "vkTreeRoot")?,
        protocol_contracts_hash: field(&fixture, "protocolContractsHash")?,
        prover_id: field(&fixture, "proverId")?,
    };
    let hints = Hints {
        previous_archive_root: field(&fixture, "previousArchiveRoot")?,
        new_archive_root: field(&fixture, "newArchiveRoot")?,
        out_hash: field(&fixture, "outHash")?,
        previous_inbox_rolling_hash: field(&fixture, "previousInboxRollingHash")?,
        end_inbox_rolling_hash: field(&fixture, "endInboxRollingHash")?,
        blob: Default::default(),
    };

    let mut checkpoints = Vec::new();
    let mut tx_dirs = Vec::new();
    for c in array(&fixture, "checkpoints")? {
        let mut blocks = Vec::new();
        for b in array(c, "blocks")? {
            let gv = array(b, "globalVariables")?
                .iter()
                .map(|v| parse(v.as_str().unwrap_or_default()))
                .collect::<Result<Vec<_>, _>>()?;
            let mut txs = Vec::new();
            for t in array(b, "txs")? {
                let kind = match t["kind"].as_str() {
                    Some("private") => TxKind::Private,
                    Some("public") => TxKind::Public,
                    _ => return Err("a transaction's kind is neither private nor public".into()),
                };
                let tx_dir = t["dir"].as_str().ok_or("a transaction has no directory")?;
                txs.push(kind);
                tx_dirs.push((kind, dir.join(tx_dir)));
            }
            blocks.push(Block { global_variables: global_variables(&gv)?, txs });
        }
        checkpoints.push(Checkpoint {
            header_hash: field(c, "headerHash")?,
            coinbase: field(c, "coinbase")?,
            fees: field(c, "fees")?,
            blocks,
        });
    }
    let header = Header {
        format_version: FORMAT_VERSION,
        constants: constants.clone(),
        hints,
        checkpoints: (0..repeat).flat_map(|_| checkpoints.iter().cloned()).collect(),
    };

    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let vks = [read(&dir.join("vks/private"))?, read(&dir.join("vks/public"))?];
    let mut bytecodes = BatchBytecodes::new();
    let mut txs = Vec::new();
    for _ in 0..repeat {
        for (kind, tx_dir) in &tx_dirs {
            let simulation = match kind {
                TxKind::Private => None,
                TxKind::Public => {
                    let bytes = read(&tx_dir.join("avm_inputs.bin"))?;
                    let inputs = avm_sim_wire::decode_avm_proving_inputs(&bytes)
                        .map_err(|e| format!("{}: {e:?}", tx_dir.display()))?;
                    let input = GuestInput::from_proving_inputs_in_batch(
                        inputs,
                        Some(constants.prover_id),
                        false,
                        &mut bytecodes,
                    )
                    .map_err(|e| format!("{}: {e:?}", tx_dir.display()))?;
                    let encoded = avm_sim_guest::encode_input(&input)
                        .map_err(|e| format!("{}: {e:?}", tx_dir.display()))?;
                    Some(avm_sim_guest::codec::from_bytes(&encoded).map_err(|e| format!("{e:?}"))?)
                }
            };
            txs.push((
                read(&tx_dir.join("public_inputs"))?,
                read(&tx_dir.join("proof"))?,
                simulation,
            ));
        }
    }
    input::frames(&header, vks, txs).map_err(|e| format!("{e:?}"))
}

fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    v[key].as_array().ok_or_else(|| format!("no array `{key}`"))
}

fn field(v: &Value, key: &str) -> Result<Fr, String> {
    parse(v[key].as_str().ok_or_else(|| format!("no field `{key}`"))?)
}

fn parse(hex: &str) -> Result<Fr, String> {
    parse_tx_hash(hex).ok_or_else(|| format!("not a field element: {hex:?}"))
}

/// `GlobalVariables` from its nine fields, in the protocol's order.
fn global_variables(f: &[Fr]) -> Result<GlobalVariables, String> {
    let [chain_id, version, block_number, slot_number, timestamp, coinbase, fee_recipient, da, l2] =
        f
    else {
        return Err("global variables are not nine fields".to_string());
    };
    let range = || "a global variable is out of range".to_string();
    Ok(GlobalVariables {
        chain_id: *chain_id,
        version: *version,
        block_number: block_number.to_u32().ok_or_else(range)?,
        slot_number: *slot_number,
        timestamp: timestamp.to_u64().ok_or_else(range)?,
        coinbase: *coinbase,
        fee_recipient: *fee_recipient,
        gas_fees: GasFees {
            fee_per_da_gas: da.to_u128().ok_or_else(range)?,
            fee_per_l2_gas: l2.to_u128().ok_or_else(range)?,
        },
    })
}
